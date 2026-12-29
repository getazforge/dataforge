//! The connections of a session, with what stops and closes it from outside.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use df_driver_api::{Canceller, Closer, DriverError};
use futures_util::StreamExt;
use mongodb::Client;
use mongodb::bson::{Document, RawBsonRef, RawDocumentBuf};
use mongodb::raw_batch_cursor::RawBatchCursor;
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::connect::CONNECT_TIMEOUT;
use crate::error;
use crate::running::{Running, Slot};
use crate::value::{self, Fields};

/// Closing waits this long for the server to hear of it.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) struct Link {
    /// `None` once the session was closed.
    client: Mutex<Option<Client>>,
    closed: watch::Sender<bool>,
    running: Slot,
}

// `Client` holds the password: never print it.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("closed", &*self.closed.borrow())
            .finish_non_exhaustive()
    }
}

impl Link {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client: Mutex::new(Some(client)),
            closed: watch::Sender::new(false),
            running: Slot::default(),
        }
    }

    /// Sends one command and waits for its reply.
    pub(crate) async fn command(
        &self,
        database: &str,
        command: Document,
    ) -> Result<RawDocumentBuf, DriverError> {
        self.run(async |client, running| {
            let reply = client
                .database(database)
                .run_command(tagged(command, running))
                .as_raw()
                .await
                .map_err(|err| error::from_mongo(&err))?;
            error::check_write(&reply)?;
            Ok(reply)
        })
        .await
    }

    /// Sends one command whose reply is a cursor, and reads up to `max` of its documents.
    pub(crate) async fn documents(
        &self,
        database: &str,
        command: Document,
        max: usize,
    ) -> Result<Vec<Fields>, DriverError> {
        self.run(async |client, running| {
            let cursor = client
                .database(database)
                .run_cursor_command(tagged(command, running))
                .comment(running.tag())
                .batch()
                .await
                .map_err(|err| error::from_mongo(&err))?;
            read(cursor, running, max).await
        })
        .await
    }

    /// Does `work` as the operation the session is running, giving up as soon as the session
    /// is closed.
    async fn run<T>(
        &self,
        work: impl AsyncFnOnce(&Client, &Running) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        let client = self.client().clone().ok_or_else(error::closed)?;
        let occupied = self.running.start();
        let running = &*occupied.running;
        let mut closed = self.closed.subscribe();
        tokio::select! {
            biased;
            _ = closed.wait_for(|closed| *closed) => Err(error::closed()),
            () = running.abandoned() => Err(error::abandoned()),
            done = work(&client, running) => done.map_err(|err| {
                match running.is_stopping() && error::is_stopped(&err) {
                    true => error::cancelled(),
                    false => err,
                }
            }),
        }
    }

    /// Ends the session here. What the server was running is still its to end.
    pub(crate) fn disconnect(&self) -> Option<Client> {
        self.closed.send_replace(true);
        self.client().take()
    }

    fn client(&self) -> MutexGuard<'_, Option<Client>> {
        // Only cloned or taken whole, so a poisoned lock holds a consistent value.
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Closes the connections without waiting for it. A client that is only dropped keeps the one
/// that watches the server until the server's next sign of life.
pub(crate) fn shut_down(client: Client) {
    // Without a runtime there is nothing left that could hold a connection open.
    if let Ok(runtime) = Handle::try_current() {
        runtime.spawn(async move { client.shutdown().immediate(true).await });
    }
}

fn tagged(mut command: Document, running: &Running) -> Document {
    command.insert("comment", running.tag());
    command
}

async fn read(
    mut cursor: RawBatchCursor,
    running: &Running,
    max: usize,
) -> Result<Vec<Fields>, DriverError> {
    let mut documents = Vec::new();
    while documents.len() < max
        && let Some(batch) = cursor.next().await
    {
        // Between two batches the server runs nothing that could be stopped.
        if running.is_stopping() {
            return Err(error::cancelled());
        }
        let batch = batch.map_err(|err| error::from_mongo(&err))?;
        let batch = batch.doc_slices().map_err(|err| error::from_mongo(&err))?;
        for document in batch.into_iter().take(max - documents.len()) {
            match document.map_err(|err| error::from_bson(&err))? {
                RawBsonRef::Document(document) => documents.push(value::fields(document)?),
                _ => return Err(error::unexpected("the query")),
            }
        }
    }
    Ok(documents)
}

#[async_trait]
impl Canceller for Link {
    async fn cancel(&self) -> Result<(), DriverError> {
        let client = self.client().clone();
        match (client, self.running.current()) {
            (Some(client), Some(running)) => running.stop(&client, CONNECT_TIMEOUT).await,
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl Closer for Link {
    async fn close(&self) {
        let running = self.running.current();
        let Some(client) = self.disconnect() else {
            return;
        };
        let end = async {
            if let Some(running) = running {
                // Best effort: the session is closed whether or not the server answers.
                let _ = running.kill(&client).await;
            }
            client.shutdown().immediate(true).await;
        };
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, end).await;
    }

    /// The crate opens a lost connection again by itself, so only closing ends a session.
    fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }
}

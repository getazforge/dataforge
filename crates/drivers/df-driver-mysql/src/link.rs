//! The part of a session that outlives a borrow of it: what is needed to reach the
//! server again and to tell a busy session that it was cancelled or closed.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{DriverError, ErrorKind};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Opts};
use tokio::sync::{Mutex, watch};

use crate::connect::CONNECT_TIMEOUT;
use crate::error;

pub(crate) struct Link {
    /// Holds the password: `KILL` has to be sent on a second connection.
    opts: Opts,
    connection_id: u32,
    closed: watch::Sender<bool>,
    cancel_requested: AtomicBool,
    /// Held while a cancel is on its way to the server.
    cancelling: Arc<Mutex<()>>,
}

// `Opts` holds the password: never print it.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("connection_id", &self.connection_id)
            .finish_non_exhaustive()
    }
}

impl Link {
    pub(crate) fn new(opts: Opts, connection_id: u32) -> Self {
        Self {
            opts,
            connection_id,
            closed: watch::Sender::new(false),
            cancel_requested: AtomicBool::new(false),
            cancelling: Arc::default(),
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    pub(crate) fn mark_closed(&self) {
        self.closed.send_replace(true);
    }

    /// Forgets the cancel of the statement before. Waits for one still on its way, as its
    /// `KILL QUERY` would stop the statement about to be sent.
    pub(crate) async fn start_statement(&self) -> Result<(), DriverError> {
        self.guard(async {
            let _cancelling = self.cancelling.lock().await;
            self.cancel_requested.store(false, Ordering::Release);
            Ok(())
        })
        .await
    }

    /// Stops the running statement, whether the server is executing it or only prepared it.
    pub(crate) async fn cancel_statement(&self) -> Result<(), DriverError> {
        let cancelling = self.cancelling.clone().lock_owned().await;
        self.cancel_requested.store(true, Ordering::Release);
        let kill = tokio::time::timeout(CONNECT_TIMEOUT, self.kill("QUERY"));
        // On a task of its own: a caller that stops polling this, or drops it, must
        // neither leave the `KILL` half sent nor keep others waiting for it.
        let sent = tokio::spawn(async move {
            let sent = kill.await;
            drop(cancelling);
            sent
        });
        match sent.await {
            Ok(Ok(sent)) => sent,
            _ => Err(DriverError::new(
                ErrorKind::Connection,
                "the cancel did not reach the server",
            )),
        }
    }

    pub(crate) fn cancel_requested(&self) -> bool {
        self.cancel_requested.load(Ordering::Acquire)
    }

    /// Fails if a cancel came while the statement was being prepared: the server ignores a
    /// `KILL QUERY` that finds the session idle, so the statement must not be executed.
    /// Waits for that `KILL` to be over, or it would stop the session's next statement.
    pub(crate) async fn check_not_cancelled(&self) -> Result<(), DriverError> {
        if !self.cancel_requested() {
            return Ok(());
        }
        drop(self.cancelling.lock().await);
        Err(error::cancelled())
    }

    /// Runs `KILL <what> <this session>` on a connection of its own.
    pub(crate) fn kill(
        &self,
        what: &'static str,
    ) -> impl Future<Output = Result<(), DriverError>> + Send + use<> {
        let (opts, id) = (self.opts.clone(), self.connection_id);
        async move {
            let mut control = Conn::new(opts).await.map_err(error::from_connect)?;
            control
                .query_drop(format!("KILL {what} {id}"))
                .await
                .map_err(error::from_mysql)?;
            control.disconnect().await.map_err(error::from_mysql)
        }
    }

    /// Runs `work` on the session's connection, giving up as soon as the session is
    /// closed, and remembers a connection that was lost.
    pub(crate) async fn guard<T>(
        &self,
        work: impl Future<Output = Result<T, DriverError>>,
    ) -> Result<T, DriverError> {
        let mut closed = self.closed.subscribe();
        let result = tokio::select! {
            biased;
            _ = closed.wait_for(|closed| *closed) => Err(error::closed()),
            result = work => result,
        };
        if matches!(&result, Err(e) if e.kind == ErrorKind::Connection) {
            self.mark_closed();
        }
        result
    }
}

/// The session's connection, dropped here once the session is closed.
pub(crate) fn live<'a>(
    conn: &'a mut Option<Conn>,
    link: &'a Link,
) -> Result<(&'a mut Conn, &'a Link), DriverError> {
    if link.is_closed() {
        *conn = None;
    }
    let conn = conn.as_mut().ok_or_else(error::closed)?;
    Ok((conn, link))
}

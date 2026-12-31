//! The connection of a session, with what stops and closes it from outside.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use df_driver_api::{Canceller, Closer, DriverError, ErrorKind};
use redis::aio::MultiplexedConnection;
use redis::{Cmd, Value};
use tokio::sync::watch;

use crate::connect::CONNECT_TIMEOUT;
use crate::dial::Dialer;
use crate::error;

pub(crate) struct Link {
    /// Stopping a command takes a second connection.
    dialer: Dialer,
    /// `None` once the session was closed or the connection lost.
    connection: Mutex<Option<MultiplexedConnection>>,
    /// The server's number for the connection, when it gives one.
    id: Option<i64>,
    closed: watch::Sender<bool>,
    cancel_requested: AtomicBool,
}

// `Dialer` holds the password: never print it.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Link {
    pub(crate) fn new(dialer: Dialer, connection: MultiplexedConnection, id: Option<i64>) -> Self {
        Self {
            dialer,
            connection: Mutex::new(Some(connection)),
            id,
            closed: watch::Sender::new(false),
            cancel_requested: AtomicBool::new(false),
        }
    }

    /// Sends one command and waits for its reply, giving up as soon as the session is
    /// closed. An error reply is an error; one inside an array is not.
    pub(crate) async fn send<W: AsRef<[u8]>>(&self, words: &[W]) -> Result<Value, DriverError> {
        let mut connection = self.connection().clone().ok_or_else(error::closed)?;
        self.cancel_requested.store(false, Ordering::Release);
        let mut command = Cmd::new();
        for word in words {
            command.arg(word.as_ref());
        }
        let mut closed = self.closed.subscribe();
        let reply = tokio::select! {
            biased;
            _ = closed.wait_for(|closed| *closed) => return Err(error::closed()),
            reply = connection.send_packed_command(&command) => reply,
        };
        let failure = match reply {
            Ok(Value::ServerError(err)) => error::from_server(&err),
            Ok(value) => return Ok(value),
            Err(err) => error::from_redis(&err),
        };
        if failure.kind == ErrorKind::Connection {
            self.disconnect();
        }
        let unblocked = failure.code.as_deref() == Some("UNBLOCKED");
        match unblocked && self.cancel_requested.load(Ordering::Acquire) {
            true => Err(error::cancelled()),
            false => Err(failure),
        }
    }

    /// Drops the connection, which ends the server's side too: a command that is blocked
    /// there stops, and an open `MULTI` is discarded.
    pub(crate) fn disconnect(&self) {
        self.closed.send_replace(true);
        self.connection().take();
    }

    fn connection(&self) -> MutexGuard<'_, Option<MultiplexedConnection>> {
        // Only cloned or taken whole, so a poisoned lock holds a consistent value.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Stops a command that waits, such as `BLPOP`. Redis runs every other one to its end:
/// a script can be stopped only by a command that stops whatever script is running,
/// which may be another client's.
#[async_trait]
impl Canceller for Link {
    async fn cancel(&self) -> Result<(), DriverError> {
        let Some(id) = self.id else {
            return Err(DriverError::new(
                ErrorKind::Unsupported,
                "this server does not let the session stop its commands",
            ));
        };
        if Closer::is_closed(self) {
            return Ok(());
        }
        self.cancel_requested.store(true, Ordering::Release);
        let unblock = async {
            let mut control = self.dialer.connect().await?;
            redis::cmd("CLIENT")
                .arg("UNBLOCK")
                .arg(id)
                .arg("ERROR")
                .exec_async(&mut control)
                .await
                .map_err(|err| error::from_redis(&err))
        };
        tokio::time::timeout(CONNECT_TIMEOUT, unblock)
            .await
            .map_err(|_| error::timed_out())?
    }
}

#[async_trait]
impl Closer for Link {
    async fn close(&self) {
        self.disconnect();
    }

    fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }
}

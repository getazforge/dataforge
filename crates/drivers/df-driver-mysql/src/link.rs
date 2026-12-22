//! The part of a session that outlives a borrow of it: what is needed to reach the
//! server again and to tell a busy session that it was cancelled or closed.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{DriverError, ErrorKind};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Opts};
use tokio::sync::watch;

use crate::error;

pub(crate) struct Link {
    /// Holds the password: `KILL` has to be sent on a second connection.
    opts: Opts,
    connection_id: u32,
    closed: watch::Sender<bool>,
    cancel_requested: AtomicBool,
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
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    pub(crate) fn mark_closed(&self) {
        self.closed.send_replace(true);
    }

    pub(crate) fn start_statement(&self) {
        self.cancel_requested.store(false, Ordering::Release);
    }

    pub(crate) fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
    }

    pub(crate) fn cancel_requested(&self) -> bool {
        self.cancel_requested.load(Ordering::Acquire)
    }

    /// Runs `KILL <what> <this session>` on a connection of its own.
    pub(crate) async fn kill(&self, what: &str) -> Result<(), DriverError> {
        let mut control = Conn::new(self.opts.clone())
            .await
            .map_err(error::from_connect)?;
        control
            .query_drop(format!("KILL {what} {}", self.connection_id))
            .await
            .map_err(error::from_mysql)?;
        control.disconnect().await.map_err(error::from_mysql)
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

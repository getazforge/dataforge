//! The part of a session that outlives a borrow of it: what tells a busy session that it
//! was cancelled or closed, and the handle that drops its connection.

use std::future::Future;
use std::net::{Shutdown, TcpStream as StdTcpStream};
use std::pin::pin;
use std::time::Duration;

use df_driver_api::{DriverError, ErrorKind};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_util::compat::Compat;

use crate::error;

pub(crate) type Client = tiberius::Client<Compat<TcpStream>>;

/// How long a cancelled read has to reach the end of the row it is in. One that takes
/// longer is waiting for the server.
const BOUNDARY_GRACE: Duration = Duration::from_millis(200);

#[derive(Debug)]
pub(crate) struct Link {
    /// A second handle on the session's socket, to shut it down from outside.
    socket: StdTcpStream,
    closed: watch::Sender<bool>,
    cancel: watch::Sender<bool>,
}

impl Link {
    pub(crate) fn new(socket: StdTcpStream) -> Self {
        Self {
            socket,
            closed: watch::Sender::new(false),
            cancel: watch::Sender::new(false),
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    pub(crate) fn mark_closed(&self) {
        self.closed.send_replace(true);
    }

    /// Ends the connection: a pending read fails at once, and the server stops the
    /// running request and rolls back.
    pub(crate) fn close(&self) {
        self.mark_closed();
        // Fails only when the socket is already disconnected.
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    pub(crate) fn start_statement(&self) {
        self.cancel.send_replace(false);
    }

    pub(crate) fn request_cancel(&self) {
        self.cancel.send_replace(true);
    }

    pub(crate) fn cancel_requested(&self) -> bool {
        *self.cancel.borrow()
    }

    /// Runs `work` until it ends or a cancel is asked for, which is `None`: the server has
    /// then still to be told, with [`crate::cancel::stop`].
    ///
    /// `tiberius` cannot go on from the middle of a row, so the work is not dropped at
    /// once: a reader sees the request between two rows and stops there by itself.
    pub(crate) async fn unless_cancelled<T>(
        &self,
        work: impl Future<Output = Result<T, DriverError>>,
    ) -> Option<Result<T, DriverError>> {
        let mut cancel = self.cancel.subscribe();
        let mut work = pin!(work);
        tokio::select! {
            biased;
            _ = cancel.wait_for(|cancel| *cancel) => {}
            outcome = &mut work => return Some(outcome),
        }
        match tokio::time::timeout(BOUNDARY_GRACE, work).await {
            // It had already run to its end.
            Ok(Ok(done)) => Some(Ok(done)),
            Ok(Err(_)) | Err(_) => None,
        }
    }

    /// Reports a failure of a closed session as such, and remembers a lost connection.
    pub(crate) fn settle<T>(&self, outcome: Result<T, DriverError>) -> Result<T, DriverError> {
        match outcome {
            Err(_) if self.is_closed() => Err(error::closed()),
            Err(e) if e.kind == ErrorKind::Connection => {
                self.close();
                Err(e)
            }
            outcome => outcome,
        }
    }
}

/// The session's connection, dropped here once the session is closed.
pub(crate) fn live<'a>(
    client: &'a mut Option<Client>,
    link: &'a Link,
) -> Result<(&'a mut Client, &'a Link), DriverError> {
    if link.is_closed() {
        *client = None;
    }
    let client = client.as_mut().ok_or_else(error::closed)?;
    Ok((client, link))
}

//! The connection's thread and the channel to it. The `rusqlite` connection never
//! leaves that thread; what outlives a borrow of the session (cancel, close) reaches it
//! through the interrupt handle and the channel.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use async_trait::async_trait;
use df_driver_api::{Canceller, Closer, DriverError, ErrorKind, Row};
use rusqlite::{Connection, InterruptHandle};
use tokio::sync::{mpsc, oneshot};

use crate::error;

/// How often a close interrupts again while the thread has not let go.
const INTERRUPT_EVERY: Duration = Duration::from_millis(50);

pub(crate) type Requests = mpsc::UnboundedReceiver<Request>;

/// Work for the connection; it gets the channel to serve a row stream.
type Work = Box<dyn FnOnce(&Connection, &mut Requests) + Send>;

pub(crate) enum Request {
    Run(Work),
    /// The next rows of the running stream.
    Batch(usize, oneshot::Sender<Result<Vec<Row>, DriverError>>),
    EndScan,
    Close,
}

pub(crate) struct Link {
    requests: mpsc::UnboundedSender<Request>,
    interrupt: InterruptHandle,
    closed: Arc<AtomicBool>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link").finish_non_exhaustive()
    }
}

impl Link {
    /// Starts the thread and opens the connection on it.
    pub(crate) async fn open(
        open: impl FnOnce() -> Result<Connection, DriverError> + Send + 'static,
    ) -> Result<Self, DriverError> {
        let (requests, inbox) = mpsc::unbounded_channel();
        let closed = Arc::new(AtomicBool::new(false));
        let (opened_tx, opened) = oneshot::channel();
        let thread_closed = closed.clone();
        thread::Builder::new()
            .name("sqlite".to_owned())
            .spawn(move || match open() {
                Ok(conn) => {
                    if opened_tx.send(Ok(conn.get_interrupt_handle())).is_ok() {
                        serve(conn, inbox, &thread_closed);
                    }
                }
                Err(e) => {
                    // Nobody to tell if `connect` was given up.
                    let _ = opened_tx.send(Err(e));
                }
            })
            .map_err(|e| DriverError::new(ErrorKind::Connection, e.to_string()))?;
        let interrupt = opened.await.map_err(|_| error::closed())??;
        Ok(Self {
            requests,
            interrupt,
            closed,
        })
    }

    pub(crate) fn send(&self, request: Request) -> Result<(), DriverError> {
        self.requests.send(request).map_err(|_| error::closed())
    }

    /// The answer to a request; a session closed meanwhile is reported as closed,
    /// whatever its interrupted statement said.
    pub(crate) async fn answer<T>(
        &self,
        reply: oneshot::Receiver<Result<T, DriverError>>,
    ) -> Result<T, DriverError> {
        match reply.await {
            Ok(Err(_)) if self.is_closed() => Err(error::closed()),
            Ok(result) => result,
            Err(_) => Err(error::closed()),
        }
    }

    /// Runs `work` on the connection's thread.
    pub(crate) async fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, DriverError> + Send + 'static,
    ) -> Result<T, DriverError> {
        let (tx, reply) = oneshot::channel();
        self.send(Request::Run(Box::new(move |conn, _| {
            let _ = tx.send(work(conn));
        })))?;
        self.answer(reply).await
    }

    /// Asks the thread to stop and drop the connection, without waiting for it.
    pub(crate) fn shut(&self) {
        self.closed.store(true, Ordering::Release);
        self.interrupt.interrupt();
        // Fails when the thread is already gone.
        let _ = self.requests.send(Request::Close);
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.requests.is_closed()
    }
}

/// Runs requests until the session closes. Dropping the connection rolls back an open
/// transaction, and dropping `inbox` fails whatever was still queued.
fn serve(conn: Connection, mut inbox: Requests, closed: &AtomicBool) {
    while let Some(request) = inbox.blocking_recv() {
        if closed.load(Ordering::Acquire) {
            break;
        }
        // `Batch` and `EndScan` left over from a stream that already ended are dropped.
        if let Request::Run(work) = request {
            work(&conn, &mut inbox);
            if closed.load(Ordering::Acquire) {
                break;
            }
        }
    }
    // Before `inbox`: a close returns when the channel does, with the file released.
    drop(conn);
}

#[async_trait]
impl Canceller for Link {
    /// Interrupts the running statement; does nothing when none is running.
    async fn cancel(&self) -> Result<(), DriverError> {
        self.interrupt.interrupt();
        Ok(())
    }
}

#[async_trait]
impl Closer for Link {
    async fn close(&self) {
        self.shut();
        // An interrupt that arrives before its statement starts is lost: repeat it
        // until the thread has dropped the connection.
        while tokio::time::timeout(INTERRUPT_EVERY, self.requests.closed())
            .await
            .is_err()
        {
            self.interrupt.interrupt();
        }
    }

    fn is_closed(&self) -> bool {
        Link::is_closed(self)
    }
}

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use df_driver_api::{Canceller, Closer};
use tokio::task::AbortHandle;

use crate::cancel::PgCanceller;
use crate::connect::CONNECT_TIMEOUT;

/// Ends a session by dropping the task that owns its socket: the client lives in the
/// session, which may be busy or borrowed, so it cannot be dropped from here.
#[derive(Debug)]
pub(crate) struct PgCloser {
    canceller: Arc<PgCanceller>,
    connection: AbortHandle,
    closed: AtomicBool,
}

impl PgCloser {
    pub(crate) fn new(canceller: Arc<PgCanceller>, connection: AbortHandle) -> Self {
        Self {
            canceller,
            connection,
            closed: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl Closer for PgCloser {
    async fn close(&self) {
        if !self.is_closed() {
            // A server running a statement would finish it before noticing that the
            // socket is gone. A cancel that fails or times out means the server cannot
            // be reached: the connection is dropped all the same.
            let _ = tokio::time::timeout(CONNECT_TIMEOUT, self.canceller.cancel()).await;
        }
        self.closed.store(true, Ordering::Release);
        self.connection.abort();
        while !self.connection.is_finished() {
            tokio::task::yield_now().await;
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.connection.is_finished()
    }
}

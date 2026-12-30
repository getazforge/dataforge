//! Ending what runs on a server when its Stop is clicked.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use df_driver_api::Canceller;

/// How often a running transfer looks whether it was stopped.
const STOP_CHECK: Duration = Duration::from_millis(50);

/// Waits for `work`, cancelling on the server what it runs once `cancel` is set.
pub(super) async fn stoppable<T>(
    work: impl Future<Output = T>,
    cancel: &AtomicBool,
    cancellers: &[Arc<dyn Canceller>],
) -> T {
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return done,
            () = tokio::time::sleep(STOP_CHECK) => {}
        }
        // Until one reaches a statement: between two there is nothing to cancel.
        if cancel.load(Ordering::Relaxed) {
            for canceller in cancellers {
                if let Err(err) = canceller.cancel().await {
                    eprintln!("df-app: cancel failed: {err}");
                }
            }
        }
    }
}

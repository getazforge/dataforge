use async_trait::async_trait;
use df_driver_api::Closer;

use crate::connect::CONNECT_TIMEOUT;
use crate::link::Link;

#[async_trait]
impl Closer for Link {
    async fn close(&self) {
        if self.is_closed() {
            return;
        }
        // First, so that a busy session lets go of its connection even when the server
        // cannot be reached.
        self.mark_closed();
        // Ends the server's side, which would otherwise finish the running statement
        // before noticing. A failure means the server cannot be reached.
        let _ = tokio::time::timeout(CONNECT_TIMEOUT, self.kill("CONNECTION")).await;
    }

    fn is_closed(&self) -> bool {
        Link::is_closed(self)
    }
}

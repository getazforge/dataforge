use async_trait::async_trait;
use df_driver_api::{Canceller, DriverError};

use crate::link::Link;

/// Stops the running statement; the session itself stays open.
#[async_trait]
impl Canceller for Link {
    async fn cancel(&self) -> Result<(), DriverError> {
        if self.is_closed() {
            return Ok(());
        }
        self.request_cancel();
        self.kill("QUERY").await
    }
}

use async_trait::async_trait;
use df_driver_api::{Canceller, DriverError};
use tokio_postgres::{CancelToken, NoTls};

use crate::error;

/// Sends PostgreSQL's out-of-band cancel request; the session itself stays open.
pub(crate) struct PgCanceller {
    token: CancelToken,
}

impl std::fmt::Debug for PgCanceller {
    // `CancelToken` holds the server's secret key for this session: never print it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgCanceller").finish_non_exhaustive()
    }
}

impl PgCanceller {
    pub(crate) fn new(token: CancelToken) -> Self {
        Self { token }
    }
}

#[async_trait]
impl Canceller for PgCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        self.token.cancel_query(NoTls).await.map_err(error::from_pg)
    }
}

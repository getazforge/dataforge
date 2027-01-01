//! Whether a data source can be connected to, by the test the app's form uses.

use super::catalog::CATALOG_TIMEOUT;
use super::{AiError, Assistant};
use crate::connection::{SourceTest, test_source};

impl Assistant {
    /// Connects to the data source `name` and disconnects.
    pub async fn test(&self, name: &str) -> Result<SourceTest, AiError> {
        let saved = self.shared(name)?;
        let test = self.connect(&saved, async |profile, secrets| {
            test_source(profile, secrets).await
        });
        tokio::time::timeout(CATALOG_TIMEOUT, test)
            .await
            .map_err(|_| AiError::TimedOut(CATALOG_TIMEOUT))?
    }
}

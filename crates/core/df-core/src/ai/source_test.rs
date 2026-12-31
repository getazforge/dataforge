//! Whether a data source can be connected to, by the test the app's form uses.

use df_driver_api::{Engine, SslMode};
use serde::Serialize;

use super::catalog::CATALOG_TIMEOUT;
use super::{AiError, Assistant};
use crate::connection::{ConnectionProfile, test_connection};

/// What a data source that connects says of itself.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SourceTest {
    pub product: String,
    pub version: String,
    /// Whether the connection to the server uses TLS; `None` for a file.
    pub encrypted: Option<bool>,
    /// The connection goes through an SSH tunnel, which is encrypted as far as its bastion.
    pub ssh_tunnel: bool,
}

impl Assistant {
    /// Connects to the data source `name` and disconnects.
    pub async fn test(&self, name: &str) -> Result<SourceTest, AiError> {
        let saved = self.shared(name)?;
        let test = self.connect(&saved, async |profile, secrets| {
            test_connection(profile, secrets).await
        });
        let server = tokio::time::timeout(CATALOG_TIMEOUT, test)
            .await
            .map_err(|_| AiError::TimedOut(CATALOG_TIMEOUT))??;
        Ok(SourceTest {
            product: server.product,
            version: server.version,
            encrypted: encrypted(&saved.profile),
            ssh_tunnel: saved.profile.ssh.is_some(),
        })
    }
}

/// Of a profile that connected: every mode but `Disable` encrypts or does not connect.
fn encrypted(profile: &ConnectionProfile) -> Option<bool> {
    let config = &profile.config;
    (config.engine != Engine::Sqlite).then_some(config.ssl_mode != SslMode::Disable)
}

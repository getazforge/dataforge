use df_driver_api::{Engine, ServerInfo, SslMode};
use forge_secrets::SecretStore;
use serde::Serialize;

use super::{ConnectionProfile, open_session};
use crate::CoreError;

/// Connects with `profile`, reads what the server is and disconnects. Saves nothing.
pub async fn test_connection(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<ServerInfo, CoreError> {
    let mut session = open_session(profile, secrets).await?;
    Ok(session.server_info().await?)
}

/// What a data source that connects says of itself.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct SourceTest {
    pub product: String,
    pub version: String,
    /// Whether the connection to the server uses TLS; `None` without a server.
    pub encrypted: Option<bool>,
    /// The connection goes through an SSH tunnel, which is encrypted as far as its bastion.
    pub ssh_tunnel: bool,
}

/// [`test_connection`], and how safe the connection was.
pub async fn test_source(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<SourceTest, CoreError> {
    let server = test_connection(profile, secrets).await?;
    Ok(SourceTest {
        product: server.product,
        version: server.version,
        encrypted: encrypted(profile),
        ssh_tunnel: profile.ssh.is_some(),
    })
}

/// Of a profile that connected: every mode but `Disable` encrypts or does not connect.
fn encrypted(profile: &ConnectionProfile) -> Option<bool> {
    let config = &profile.config;
    let has_server = config.engine != Engine::Sqlite && profile.ddl.is_none();
    has_server.then_some(config.ssl_mode != SslMode::Disable)
}

use df_driver_api::ServerInfo;
use forge_secrets::SecretStore;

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

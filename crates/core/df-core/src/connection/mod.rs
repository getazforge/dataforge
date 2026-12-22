//! Connection profiles and the sessions opened from them.

mod open_sessions;
mod test_connection;

use df_driver_api::{ConnectionConfig, Engine, Session};
use forge_secrets::{SecretRef, SecretStore};

use crate::CoreError;

pub use open_sessions::OpenSessions;
pub use test_connection::test_connection;

/// A saved connection: the configuration plus a reference to its password, never the
/// password itself (P-06).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub config: ConnectionConfig,
    pub password: Option<SecretRef>,
    /// The name the sessions give the server; `None` for `DataForge`.
    pub application_name: Option<String>,
}

/// Opens a new session for `profile`, resolving its password from `secrets`.
pub async fn open_session(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<Box<dyn Session>, CoreError> {
    let password = match &profile.password {
        Some(reference) => Some(
            secrets
                .get(reference)?
                .ok_or_else(|| CoreError::MissingPassword(profile.config.name.clone()))?,
        ),
        None => None,
    };
    let password = password.as_deref().map(String::as_str);
    let session: Box<dyn Session> = match profile.config.engine {
        Engine::Postgres => Box::new(
            df_driver_postgres::connect_as(
                &profile.config,
                password,
                profile.application_name.as_deref(),
            )
            .await?,
        ),
        other => return Err(CoreError::UnsupportedEngine(other)),
    };
    tracing::info!(
        data_source = profile.config.name,
        engine = %profile.config.engine,
        host = profile.config.host,
        port = profile.config.port,
        "session connected"
    );
    Ok(session)
}

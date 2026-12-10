use df_driver_api::{ConnectionConfig, Engine, Session};
use forge_secrets::{SecretRef, SecretStore};

use crate::CoreError;

/// A saved connection: the configuration plus a reference to its password, never the
/// password itself (P-06).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub config: ConnectionConfig,
    pub password: Option<SecretRef>,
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
    match profile.config.engine {
        Engine::Postgres => Ok(Box::new(
            df_driver_postgres::connect(&profile.config, password).await?,
        )),
        other => Err(CoreError::UnsupportedEngine(other)),
    }
}

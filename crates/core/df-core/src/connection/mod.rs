//! Connection profiles and the sessions opened from them.

mod catalog;
mod drivers;
mod exposure;
mod holding;
mod open_sessions;
mod profiles;
mod secrets;
mod test_connection;
mod tunnel;

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, Session};
use forge_secrets::{Secret, SecretRef, SecretStore};

use crate::CoreError;
use crate::ddl_source::{DdlSession, DdlSource};
use drivers::Driver;

pub use catalog::search_engines;
pub use drivers::{BundledDriver, bundled_drivers, driver_properties};
pub use exposure::Exposure;
pub(crate) use exposure::is_remote;
pub use open_sessions::{OpenSessions, SessionId, SessionInfo};
pub(crate) use profiles::Listing;
pub use profiles::{
    AiAccess, Environment, PasswordStorage, ProfileError, ProfileStore, SavedProfile, SourceColor,
    SourceLabel,
};
#[cfg(test)]
pub(crate) use profiles::{Fixture, Locked};
pub use secrets::{Asked, GivenSecrets, KeptSecret, SecretKind, SshTunnel};
pub use test_connection::{SourceTest, test_connection, test_source};
pub use tunnel::test_tunnel;
pub(crate) use tunnel::through;

pub use df_driver_tls::fingerprint as certificate_fingerprint;

/// The name DataForge's passwords go by in the OS keychain.
pub const KEYCHAIN_SERVICE: &str = "DataForge";

/// A saved connection: the configuration plus references to its secrets, never the
/// secrets themselves (P-06).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub config: ConnectionConfig,
    pub password: Option<SecretRef>,
    /// The name the sessions give the server; `None` for `DataForge`.
    pub application_name: Option<String>,
    /// The bastion to go through; `config`'s host and port are then as it sees them.
    pub ssh: Option<SshTunnel>,
    /// Set on a data source that is built from SQL files: nothing is connected to, and
    /// of `config` only the name and the engine, whose dialect the files are in, count.
    pub ddl: Option<DdlSource>,
}

/// Opens a new session for `profile`, resolving its password from `secrets`.
pub async fn open_session(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<Box<dyn Session>, CoreError> {
    if let Some(ddl) = &profile.ddl {
        return Ok(Box::new(DdlSession::open(ddl)?));
    }
    if let Some(ssh) = &profile.ssh {
        return tunnel::open_tunneled(ssh, profile, secrets).await;
    }
    let engine = profile.config.engine;
    if profile.config.trusted_certificate.is_some() && !takes_trusted_certificate(engine) {
        let message = format!("the {engine} driver cannot check a trusted certificate");
        return Err(DriverError::new(ErrorKind::Unsupported, message).into());
    }
    let driver = Driver::for_engine(engine).ok_or(CoreError::UnsupportedEngine(engine))?;
    let password = password(profile, secrets)?;
    let password = password.as_deref().map(String::as_str);
    let session: Box<dyn Session> = match driver {
        Driver::Postgres => Box::new(
            df_driver_postgres::connect_as(
                &profile.config,
                password,
                profile.application_name.as_deref(),
            )
            .await?,
        ),
        Driver::MySql | Driver::MariaDb => {
            Box::new(df_driver_mysql::connect(&profile.config, password).await?)
        }
        Driver::Sqlite => Box::new(df_driver_sqlite::connect(&profile.config).await?),
        Driver::SqlServer => Box::new(df_driver_mssql::connect(&profile.config, password).await?),
        Driver::MongoDb => Box::new(df_driver_mongodb::connect(&profile.config, password).await?),
        Driver::Redis => Box::new(df_driver_redis::connect(&profile.config, password).await?),
    };
    tracing::info!(
        data_source = profile.config.name,
        engine = %profile.config.engine,
        host = profile.config.host,
        host_addr = profile.config.host_addr.map(tracing::field::display),
        port = profile.config.port,
        "session connected"
    );
    Ok(session)
}

/// Whether the engine's driver can hold the server to one certificate.
fn takes_trusted_certificate(engine: Engine) -> bool {
    matches!(engine, Engine::Postgres | Engine::Redis)
}

/// Whether both lead to the same server, which a trusted certificate is of.
pub fn is_same_server(one: &ConnectionConfig, other: &ConnectionConfig) -> bool {
    one.engine == other.engine && one.host == other.host && one.port == other.port
}

/// The profile's stored password; `None` when it connects without one.
pub(crate) fn password(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<Option<Secret>, CoreError> {
    let Some(reference) = &profile.password else {
        return Ok(None);
    };
    secrets
        .get(reference)?
        .map(Some)
        .ok_or_else(|| CoreError::MissingPassword(profile.config.name.clone()))
}

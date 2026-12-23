//! The data sources the cases name, matching `docs/research/datagrip/env/docker-compose.yml`.

use anyhow::{Result, anyhow};
use df_core::ConnectionProfile;
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

/// The compose service holding the default PostgreSQL data source.
pub(super) const DEFAULT_SERVICE: &str = "pg-a";

/// The throwaway password of the loopback-only synthetic containers; override with
/// `DFAUDIT_PASSWORD` if the stack was created with another one.
const DEFAULT_PASSWORD: &str = "Audit_pass1!";

/// The compose service that serves TLS, with a self-signed certificate.
pub(super) const TLS_SERVICE: &str = "pg-b";

/// (name, port, SSL mode) of each PostgreSQL data source; the first is the default.
const POSTGRES_SOURCES: [(&str, u16, SslMode); 2] = [
    (DEFAULT_SERVICE, 55432, SslMode::Disable),
    (TLS_SERVICE, 55433, SslMode::Require),
];

pub(super) fn profile(name: &str) -> Result<ConnectionProfile> {
    POSTGRES_SOURCES
        .into_iter()
        .find(|(n, ..)| *n == name)
        .map(|(name, port, ssl_mode)| postgres_profile(name, port, ssl_mode))
        .ok_or_else(|| anyhow!("unknown data source `{name}`"))
}

pub(super) fn default_postgres() -> ConnectionProfile {
    let [(name, port, ssl_mode), _] = POSTGRES_SOURCES;
    postgres_profile(name, port, ssl_mode)
}

/// The database file of a SQLite case.
pub(super) fn sqlite_file(path: &str) -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: "sqlite".to_owned(),
            engine: Engine::Sqlite,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: path.to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
        },
        password: None,
        application_name: None,
        ssh: None,
    }
}

/// Puts each data source's password in the in-memory store; the OS keychain is never
/// used by tests (P-06).
pub(super) fn store_passwords(store: &MemoryStore) -> Result<()> {
    let password =
        std::env::var("DFAUDIT_PASSWORD").unwrap_or_else(|_| DEFAULT_PASSWORD.to_owned());
    for (name, ..) in POSTGRES_SOURCES {
        store.set(&SecretRef::new(name), Secret::new(password.clone()))?;
    }
    Ok(())
}

fn postgres_profile(name: &str, port: u16, ssl_mode: SslMode) -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: name.to_owned(),
            engine: Engine::Postgres,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
            ssl_mode,
        },
        password: Some(SecretRef::new(name)),
        application_name: None,
        ssh: None,
    }
}

//! The data sources the cases name, matching `docs/research/datagrip/env/docker-compose.yml`.

use anyhow::{Result, anyhow};
use df_core::ConnectionProfile;
use df_driver_api::{ConnectionConfig, Engine};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

/// The compose service holding the default PostgreSQL data source.
pub(super) const DEFAULT_SERVICE: &str = "pg-a";

/// The throwaway password of the loopback-only synthetic containers; override with
/// `DFAUDIT_PASSWORD` if the stack was created with another one.
const DEFAULT_PASSWORD: &str = "Audit_pass1!";

/// (name, port) of each PostgreSQL data source; the first is the default. `pg-b` only
/// accepts TLS, which the driver does not support yet (DG-CON-010).
const POSTGRES_SOURCES: [(&str, u16); 2] = [("pg-a", 55432), ("pg-b", 55433)];

pub(super) fn profile(name: &str) -> Result<ConnectionProfile> {
    POSTGRES_SOURCES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(name, port)| postgres_profile(name, *port))
        .ok_or_else(|| anyhow!("unknown data source `{name}`"))
}

pub(super) fn default_postgres() -> ConnectionProfile {
    let (name, port) = POSTGRES_SOURCES[0];
    postgres_profile(name, port)
}

/// Puts each data source's password in the in-memory store; the OS keychain is never
/// used by tests (P-06).
pub(super) fn store_passwords(store: &MemoryStore) -> Result<()> {
    let password =
        std::env::var("DFAUDIT_PASSWORD").unwrap_or_else(|_| DEFAULT_PASSWORD.to_owned());
    for (name, _) in POSTGRES_SOURCES {
        store.set(&SecretRef::new(name), Secret::new(password.clone()))?;
    }
    Ok(())
}

fn postgres_profile(name: &str, port: u16) -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: name.to_owned(),
            engine: Engine::Postgres,
            host: "127.0.0.1".to_owned(),
            port,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
        },
        password: Some(SecretRef::new(name)),
        application_name: None,
    }
}

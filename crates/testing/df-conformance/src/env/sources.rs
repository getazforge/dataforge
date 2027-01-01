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

/// The compose service and data source for MySQL, where the cases log in as `root`.
pub(super) const MYSQL_SERVICE: &str = "mysql";

/// The compose service and data source for MariaDB. The cases log in as `root` as well:
/// they create databases, and `audit` has rights on `shop` alone.
pub(super) const MARIADB_SERVICE: &str = "mariadb";

/// The compose service and data source for SQL Server, where the cases log in as `sa`.
pub(super) const MSSQL_SERVICE: &str = "mssql";

/// The compose service and data source for Redis, which asks for no login.
pub(super) const REDIS_SERVICE: &str = "redis";

/// The compose service and data source for MongoDB, whose users are in `admin`.
pub(super) const MONGODB_SERVICE: &str = "mongo";

/// (name, port, SSL mode) of each PostgreSQL data source; the first is the default.
const POSTGRES_SOURCES: [(&str, u16, SslMode); 2] = [
    (DEFAULT_SERVICE, 55432, SslMode::Disable),
    (TLS_SERVICE, 55433, SslMode::Require),
];

pub(super) fn profile(name: &str) -> Result<ConnectionProfile> {
    if name == MYSQL_SERVICE {
        return Ok(mysql());
    }
    if name == MARIADB_SERVICE {
        return Ok(mariadb());
    }
    if name == MSSQL_SERVICE {
        return Ok(mssql());
    }
    if name == REDIS_SERVICE {
        return Ok(redis());
    }
    if name == MONGODB_SERVICE {
        return Ok(mongodb());
    }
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

pub(super) fn mysql() -> ConnectionProfile {
    server_profile(
        MYSQL_SERVICE,
        Engine::MySql,
        53306,
        "root",
        SslMode::Disable,
    )
}

pub(super) fn mariadb() -> ConnectionProfile {
    server_profile(
        MARIADB_SERVICE,
        Engine::MariaDb,
        53307,
        "root",
        SslMode::Disable,
    )
}

pub(super) fn mssql() -> ConnectionProfile {
    server_profile(
        MSSQL_SERVICE,
        Engine::SqlServer,
        51433,
        "sa",
        SslMode::Disable,
    )
}

pub(super) fn redis() -> ConnectionProfile {
    let mut profile = server_profile(REDIS_SERVICE, Engine::Redis, 56379, "", SslMode::Disable);
    profile.config.database = "0".to_owned();
    profile.config.user = None;
    profile.password = None;
    profile
}

pub(super) fn mongodb() -> ConnectionProfile {
    server_profile(
        MONGODB_SERVICE,
        Engine::MongoDb,
        57017,
        "audit",
        SslMode::Disable,
    )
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
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: None,
        application_name: None,
        ssh: None,
        ddl: None,
    }
}

/// The password of every server of the stack.
pub(super) fn password() -> String {
    std::env::var("DFAUDIT_PASSWORD").unwrap_or_else(|_| DEFAULT_PASSWORD.to_owned())
}

/// Puts each data source's password in the in-memory store; the OS keychain is never
/// used by tests (P-06).
pub(super) fn store_passwords(store: &MemoryStore) -> Result<()> {
    let password = password();
    let postgres = POSTGRES_SOURCES.map(|(name, ..)| name);
    let others = [
        MYSQL_SERVICE,
        MARIADB_SERVICE,
        MSSQL_SERVICE,
        MONGODB_SERVICE,
    ];
    for name in postgres.into_iter().chain(others) {
        store.set(&SecretRef::new(name), Secret::new(password.clone()))?;
    }
    Ok(())
}

fn postgres_profile(name: &str, port: u16, ssl_mode: SslMode) -> ConnectionProfile {
    server_profile(name, Engine::Postgres, port, "audit", ssl_mode)
}

/// A loopback container's `shop` database; its password is stored under the source's name.
fn server_profile(
    name: &str,
    engine: Engine,
    port: u16,
    user: &str,
    ssl_mode: SslMode,
) -> ConnectionProfile {
    ConnectionProfile {
        config: ConnectionConfig {
            name: name.to_owned(),
            engine,
            host: "127.0.0.1".to_owned(),
            host_addr: None,
            port,
            database: "shop".to_owned(),
            user: Some(user.to_owned()),
            read_only: false,
            ssl_mode,
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: Some(SecretRef::new(name)),
        application_name: None,
        ssh: None,
        ddl: None,
    }
}

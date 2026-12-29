//! The test environment: the `dfaudit` containers, the data sources the cases name,
//! the database a MySQL, MariaDB, SQL Server, SQLite, MongoDB or Redis case runs on, and an
//! independent native client for setup, teardown and state checks.

mod compose;
pub mod fixtures;
mod mongodb;
mod mssql;
mod mysql;
mod native;
mod redis;
mod sources;
mod sqlite;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use forge_secrets::MemoryStore;

pub use mssql::mssql_skipped;
pub use native::{Native, TextRows};
pub use sqlite::SqliteCase;

/// The engine of a case that exercises the app alone, with no database.
pub const NO_ENGINE: &str = "none";

pub const SQLITE_ENGINE: &str = "sqlite";

/// The operations that work on a SQLite file; its other cases are reported pending.
pub const SQLITE_OPS: &[&str] = &["create_table", "grid_edit", "modify_table"];

pub const MYSQL_ENGINE: &str = "mysql";

/// The operations that work on MySQL; its other cases are reported pending.
pub const MYSQL_OPS: &[&str] = &[
    "connect",
    "create_table",
    "dump",
    "dump_restore",
    "grid_edit",
    "modify_table",
    "run_script",
    "switch_schema",
];

pub const MARIADB_ENGINE: &str = "mariadb";

/// The operations that work on MariaDB, which are MySQL's without the dumps: they need
/// MariaDB's own tools. Its other cases are reported pending.
pub const MARIADB_OPS: &[&str] = &[
    "connect",
    "create_table",
    "grid_edit",
    "modify_table",
    "run_script",
    "switch_schema",
];

pub const MSSQL_ENGINE: &str = "mssql";

/// The operations that work on SQL Server; its other cases are reported pending.
pub const MSSQL_OPS: &[&str] = &[
    "create_table",
    "explain",
    "grid_edit",
    "modify_table",
    "run_script",
];

pub const REDIS_ENGINE: &str = "redis";

/// The operations that work on Redis; its other cases are reported pending.
pub const REDIS_OPS: &[&str] = &["connect", "key_edit", "run_statement"];

pub const MONGODB_ENGINE: &str = "mongodb";

/// The operations that work on MongoDB; its other cases are reported pending.
pub const MONGODB_OPS: &[&str] = &["grid_edit", "introspect"];

/// Engines whose cases this harness can run today; the others are reported pending.
pub const SUPPORTED_ENGINES: &[&str] = &[
    "postgres",
    "postgres-tls",
    MYSQL_ENGINE,
    MARIADB_ENGINE,
    MSSQL_ENGINE,
    SQLITE_ENGINE,
    REDIS_ENGINE,
    MONGODB_ENGINE,
    NO_ENGINE,
];

/// The servers a run reaches besides PostgreSQL, so that only those are started.
#[derive(Clone, Copy, Debug)]
pub struct Servers {
    pub mysql: bool,
    pub mariadb: bool,
    pub mssql: bool,
    pub redis: bool,
    pub mongodb: bool,
}

#[derive(Debug)]
pub struct Env {
    pub secrets: Arc<MemoryStore>,
    /// `tests/conformance/golden`, the expected files cases compare against.
    pub golden_dir: PathBuf,
    /// Where operations write files. On disk, not `/tmp`: exports can be large.
    pub work_dir: PathBuf,
    /// Native client on the default data source, outside the code under test.
    pub native: Native,
    /// The connection used when a case names none.
    default_profile: ConnectionProfile,
}

impl Env {
    /// Starts the PostgreSQL container if needed and connects the native client. MySQL,
    /// MariaDB, SQL Server, Redis and MongoDB are started and waited for only when `servers` asks for them.
    pub async fn start(
        repo_root: &Path,
        manage_containers: bool,
        servers: Servers,
    ) -> Result<Self> {
        if manage_containers {
            compose::ensure_running(&compose_file(repo_root), sources::DEFAULT_SERVICE).await?;
        }
        let secrets = Arc::new(MemoryStore::default());
        sources::store_passwords(&secrets)?;
        let native = Native::connect(&sources::default_postgres(), secrets.as_ref()).await?;
        if !native.has_relation("perf.events").await? {
            bail!(
                "the PostgreSQL seed is missing; recreate the dfaudit stack (see tests/conformance/README.md)"
            );
        }
        fixtures::create_audit_demo(&native).await?;
        if servers.mysql {
            if manage_containers {
                compose::start(&compose_file(repo_root), sources::MYSQL_SERVICE).await?;
            }
            mysql::wait_for_seed(&sources::mysql(), secrets.as_ref()).await?;
        }
        if servers.mariadb {
            if manage_containers {
                compose::start(&compose_file(repo_root), sources::MARIADB_SERVICE).await?;
            }
            mysql::wait_for_seed(&sources::mariadb(), secrets.as_ref()).await?;
        }
        if servers.mssql {
            if manage_containers {
                compose::start(&compose_file(repo_root), sources::MSSQL_SERVICE).await?;
            }
            mssql::wait_for_seed(secrets.as_ref(), manage_containers).await?;
        }
        if servers.redis {
            if manage_containers {
                compose::start(&compose_file(repo_root), sources::REDIS_SERVICE).await?;
            }
            // Retries until the server answers, which a new container does at once.
            Native::connect(&sources::redis(), secrets.as_ref()).await?;
        }
        if servers.mongodb {
            if manage_containers {
                compose::start(&compose_file(repo_root), sources::MONGODB_SERVICE).await?;
            }
            // Retries until the server answers an authenticated `ping` with its seed loaded.
            Native::connect(&sources::mongodb(), secrets.as_ref()).await?;
        }
        let work_dir = work_dir();
        std::fs::create_dir_all(&work_dir)?;
        Ok(Self {
            secrets,
            golden_dir: repo_root.join("tests/conformance/golden"),
            work_dir,
            native,
            default_profile: sources::default_postgres(),
        })
    }

    /// The saved connection a case calls `data_source`.
    pub fn profile(&self, data_source: &str) -> Result<ConnectionProfile> {
        sources::profile(data_source)
    }

    /// The saved connection to the server a case calls `engine`.
    pub fn engine_profile(&self, engine: &str) -> Result<ConnectionProfile> {
        sources::profile(match engine {
            "postgres" => sources::DEFAULT_SERVICE,
            "postgres-tls" => sources::TLS_SERVICE,
            MONGODB_ENGINE => sources::MONGODB_SERVICE,
            // The others are named after their engine.
            other => other,
        })
    }

    /// This environment with `profile` as its default data source and its native client.
    async fn case_on(&self, profile: ConnectionProfile) -> Result<Env> {
        Ok(Env {
            secrets: Arc::clone(&self.secrets),
            golden_dir: self.golden_dir.clone(),
            work_dir: self.work_dir.clone(),
            native: Native::connect(&profile, self.secrets.as_ref()).await?,
            default_profile: profile,
        })
    }

    /// The connection used when a case names none.
    pub fn default_profile(&self) -> ConnectionProfile {
        self.default_profile.clone()
    }
}

fn work_dir() -> PathBuf {
    let cache = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".cache"))
        .unwrap_or_else(std::env::temp_dir);
    cache.join("dataforge-conformance")
}

fn compose_file(repo_root: &Path) -> PathBuf {
    repo_root.join("tests/conformance/env/docker-compose.yml")
}

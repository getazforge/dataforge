//! The test environment: the `dfaudit` containers, the data sources the cases name,
//! the database file of a SQLite case, and an independent native client for setup,
//! teardown and state checks.

mod compose;
pub mod fixtures;
mod native;
mod sources;
mod sqlite;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use forge_secrets::MemoryStore;

pub use native::{Native, TextRows};

/// The engine of a case that exercises the app alone, with no database.
pub const NO_ENGINE: &str = "none";

pub const SQLITE_ENGINE: &str = "sqlite";

/// The operations that work on a SQLite file; its other cases are reported pending.
pub const SQLITE_OPS: &[&str] = &["create_table", "grid_edit", "modify_table"];

/// Engines whose cases this harness can run today; the others are reported pending.
pub const SUPPORTED_ENGINES: &[&str] = &["postgres", "postgres-tls", SQLITE_ENGINE, NO_ENGINE];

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
    /// Starts the PostgreSQL container if needed and connects the native client.
    pub async fn start(repo_root: &Path, manage_containers: bool) -> Result<Self> {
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

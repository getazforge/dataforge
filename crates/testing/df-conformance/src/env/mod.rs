//! The test environment: the `dfaudit` containers, the data sources the cases name,
//! and an independent native client for setup, teardown and state checks.

mod compose;
pub mod fixtures;
mod native;
mod sources;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use df_core::ConnectionProfile;
use forge_secrets::MemoryStore;

pub use native::{Native, TextRows};

/// Engines whose cases this harness can run today; the others are reported pending.
pub const SUPPORTED_ENGINES: &[&str] = &["postgres"];

#[derive(Debug)]
pub struct Env {
    pub secrets: Arc<MemoryStore>,
    /// Native client on the default PostgreSQL data source, outside the code under test.
    pub native: Native,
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
        Ok(Self { secrets, native })
    }

    /// The saved connection a case calls `data_source`.
    pub fn profile(&self, data_source: &str) -> Result<ConnectionProfile> {
        sources::profile(data_source)
    }

    /// The connection used when a case names none.
    pub fn default_profile(&self) -> ConnectionProfile {
        sources::default_postgres()
    }
}

fn compose_file(repo_root: &Path) -> PathBuf {
    repo_root.join("docs/research/datagrip/env/docker-compose.yml")
}

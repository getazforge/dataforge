//! A saved data source as the app uses it: what its sessions are opened from, and what the
//! UI shows of it.

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use df_core::connection::{Exposure, ProfileStore, SavedProfile};
use df_driver_api::Engine;
use forge_secrets::SecretStore;

/// The saved profiles of a configuration folder.
pub fn profile_store(config_dir: &Path, secrets: Arc<dyn SecretStore>) -> ProfileStore {
    ProfileStore::in_config_dir(config_dir, secrets)
}

/// Tells the data sources of one run of the app apart, the same through renames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceKey(pub(super) u64);

impl SourceKey {
    /// One that no other source has. The default is left for a console without a source.
    pub(super) fn next() -> Self {
        static MADE: AtomicU64 = AtomicU64::new(1);
        Self(MADE.fetch_add(1, Ordering::Relaxed))
    }

    /// The key written as `text`.
    pub fn read(text: &str) -> Option<Self> {
        text.parse().ok().map(Self)
    }
}

impl fmt::Display for SourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What the sessions are opened from.
#[derive(Clone, Debug)]
pub struct ActiveSource {
    /// Reads the password, each time a session opens.
    pub store: Arc<ProfileStore>,
    pub saved: SavedProfile,
}

/// What the UI shows of a source.
#[derive(Clone, Debug)]
pub struct DataSource {
    pub name: String,
    pub engine: Engine,
    /// As typed in the data source; empty when its engine has none, or for the default.
    pub database: String,
    pub exposure: Option<Exposure>,
}

impl From<&SavedProfile> for DataSource {
    fn from(saved: &SavedProfile) -> Self {
        let config = &saved.profile.config;
        Self {
            name: config.name.clone(),
            engine: config.engine,
            database: config.database.clone(),
            exposure: Exposure::of(&saved.profile),
        }
    }
}

impl DataSource {
    /// The database that holds the schemas, for the explorer. `None` when its name is not
    /// known, or for an engine whose schemas are the databases themselves.
    pub fn database_node(&self) -> Option<&str> {
        let database = self.database.as_str();
        let name = match self.engine {
            Engine::Postgres | Engine::SqlServer => database,
            // The path of a file.
            Engine::Sqlite => Path::new(database).file_name()?.to_str()?,
            Engine::MySql | Engine::MariaDb | Engine::MongoDb | Engine::Redis => return None,
        };
        (!name.is_empty()).then_some(name)
    }
}

//! The data source the app connects to: the first of the saved ones, until one can be
//! chosen while the app runs.

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{ProfileStore, SavedProfile};
use df_driver_api::Engine;
use forge_secrets::SecretStore;

/// What the app says where it would connect, when nothing is saved.
pub const NO_SOURCE: &str = "No data sources";

/// The saved profiles of a configuration folder.
pub fn profile_store(config_dir: &Path, secrets: Arc<dyn SecretStore>) -> ProfileStore {
    ProfileStore::new(config_dir.join("profiles"), secrets)
}

/// What the sessions are opened from.
#[derive(Debug)]
pub struct ActiveSource {
    /// Reads the password, each time a session opens.
    pub store: ProfileStore,
    pub saved: SavedProfile,
}

impl ActiveSource {
    /// The first saved profile by name, or why there is none.
    pub fn first_saved(
        config_dir: Option<&Path>,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, String> {
        let store = profile_store(config_dir.ok_or(NO_SOURCE)?, secrets);
        let saved = store.load_all().map_err(|error| error.to_string())?;
        let saved = saved.into_iter().next().ok_or(NO_SOURCE)?;
        Ok(Self { store, saved })
    }
}

/// What the UI shows of the active source.
#[derive(Clone, Debug)]
pub struct DataSource {
    pub name: String,
    pub engine: Engine,
    /// As typed in the data source; empty when its engine has none, or for the default.
    pub database: String,
}

impl From<&ActiveSource> for DataSource {
    fn from(source: &ActiveSource) -> Self {
        let config = &source.saved.profile.config;
        Self {
            name: config.name.clone(),
            engine: config.engine,
            database: config.database.clone(),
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

//! What an AI assistant may do with the saved data sources: the ones whose AI access is
//! on, read-only, and without ever being given a password. `dataforge-mcp` offers it
//! over MCP.

mod add;
mod catalog;
mod cursor;
mod ddl;
mod edit;
pub(crate) mod guard;
mod limits;
pub(crate) mod read;
mod showplan;
mod source_test;

use std::sync::Arc;
use std::time::Duration;

use df_driver_api::{Engine, Session};
use forge_secrets::{MemoryStore, SecretStore};
use serde::Serialize;

use crate::CoreError;
use crate::connection::{
    AiAccess, ConnectionProfile, ProfileError, ProfileStore, SavedProfile, SecretKind, open_session,
};
use crate::connection_form::EditError;

use cursor::Cursors;

pub use add::NewSource;
pub use catalog::{Description, Entry, ObjectFilter, Page};
pub use ddl::Ddl;
pub use edit::{EditedSource, SourceEdit};
pub use read::ReadAnswer;

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    /// Also for a name no data source has, so that the names of the others stay unknown.
    #[error("no data source called `{0}` has AI access")]
    NotShared(String),
    #[error("{0} is not supported yet")]
    Unsupported(Engine),
    #[error("save the {0} of `{1}` in the keychain: open it in DataForge")]
    NotInKeychain(SecretKind, String),
    #[error("refused: {0}")]
    Refused(&'static str),
    #[error("stopped after {} seconds", .0.as_secs())]
    TimedOut(Duration),
    #[error(
        "there is no open cursor `{0}`: one closes with its last row, after {unused} seconds \
         without use, or to make room for newer ones; run the query again",
        unused = cursor::UNUSED.as_secs()
    )]
    CursorGone(String),
    #[error("DataForge cannot write the DDL of this kind of object on {0} yet")]
    NoDdl(Engine),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Core(#[from] CoreError),
}

impl AiError {
    /// As [`CoreError::driver_error`].
    pub fn driver_error(&self) -> Option<&df_driver_api::DriverError> {
        match self {
            Self::Core(error) => error.driver_error(),
            _ => None,
        }
    }
}

impl From<df_driver_api::DriverError> for AiError {
    fn from(error: df_driver_api::DriverError) -> Self {
        Self::Core(error.into())
    }
}

impl From<ProfileError> for AiError {
    fn from(error: ProfileError) -> Self {
        Self::Core(error.into())
    }
}

/// Whether an assistant can use the data source of `profile`: one with a server, of an
/// engine that is read here.
pub fn supports(profile: &ConnectionProfile) -> bool {
    profile.ddl.is_none() && reads(profile.config.engine)
}

fn reads(engine: Engine) -> bool {
    !matches!(engine, Engine::MongoDb | Engine::Redis)
}

/// Whether the user shared `saved`. One made of DDL files has no server to share.
fn is_shared(saved: &SavedProfile) -> bool {
    saved.profile.ddl.is_none() && saved.ai_access != AiAccess::Off
}

/// A data source as the assistant is told of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceInfo {
    pub name: String,
    pub engine: String,
    pub database: String,
}

/// The saved data sources as an assistant may use them. Every call opens a session of
/// its own and closes it, so nothing a statement leaves behind outlives its call. Only a
/// query with more rows keeps its session, for its next pages: see `cursor`.
#[derive(Debug)]
pub struct Assistant {
    store: ProfileStore,
    cursors: Cursors,
}

impl Assistant {
    pub fn new(config_dir: &std::path::Path, keychain: Arc<dyn SecretStore>) -> Self {
        Self {
            store: ProfileStore::in_config_dir(config_dir, keychain),
            cursors: Cursors::default(),
        }
    }

    /// The data sources with AI access.
    pub fn sources(&self) -> Result<Vec<SourceInfo>, AiError> {
        let saved = self.store.load_all()?;
        let shared = saved.into_iter().filter(is_shared);
        Ok(shared
            .map(|saved| {
                let config = saved.profile.config;
                SourceInfo {
                    name: config.name,
                    engine: config.engine.to_string(),
                    database: config.database,
                }
            })
            .collect())
    }

    /// The data source called `name`, if the assistant may use it.
    fn shared(&self, name: &str) -> Result<SavedProfile, AiError> {
        let saved = self
            .store
            .load(name)
            .ok()
            .filter(|saved| saved.profile.config.name == name && is_shared(saved))
            .ok_or_else(|| AiError::NotShared(name.to_owned()))?;
        let engine = saved.profile.config.engine;
        if !reads(engine) {
            return Err(AiError::Unsupported(engine));
        }
        Ok(saved)
    }

    /// A new session on `saved`.
    async fn open(&self, saved: &SavedProfile) -> Result<Box<dyn Session>, AiError> {
        self.connect(saved, async |profile, secrets| {
            open_session(profile, secrets).await
        })
        .await
    }

    /// Runs `connect` on `saved`, read-only where the server has such sessions. The
    /// secrets come from the keychain alone: nobody is there to be asked.
    async fn connect<T>(
        &self,
        saved: &SavedProfile,
        connect: impl AsyncFnOnce(&ConnectionProfile, &MemoryStore) -> Result<T, CoreError>,
    ) -> Result<T, AiError> {
        let mut profile = saved.profile.clone();
        profile.config.read_only = profile.config.engine != Engine::SqlServer;
        let opened = self
            .store
            .with_secrets(
                saved,
                |_| None,
                async |secrets| connect(&profile, &secrets).await,
            )
            .await;
        opened.map_err(|error| match error {
            CoreError::Profile(ProfileError::MissingPassword(name))
            | CoreError::MissingPassword(name) => {
                AiError::NotInKeychain(SecretKind::Password, name)
            }
            CoreError::Profile(ProfileError::MissingSshSecret { kind, connection }) => {
                AiError::NotInKeychain(kind, connection)
            }
            other => other.into(),
        })
    }
}

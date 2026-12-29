//! The changes the dialog makes to the working list. Nothing here touches the store.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{Secret, SecretRef};

use super::{DataSourceEditor, SourceId};
use crate::connection::{
    AiAccess, BundledDriver, ConnectionProfile, PasswordStorage, SavedProfile, SourceLabel,
};
use crate::connection_form::UrlEngine;
use crate::connection_form::draft::free_name;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("there is already a connection called `{0}`")]
    NameTaken(String),
    #[error("that data source is no longer in the list")]
    UnknownSource,
}

impl DataSourceEditor {
    /// Adds a data source for the engine's local server, without a password, under a
    /// name after the engine that no other has.
    pub fn create(&mut self, driver: BundledDriver) -> SourceId {
        let (host, port) = match (driver.engine, UrlEngine::from_engine(driver.engine)) {
            (_, Some(engine)) => ("localhost", engine.default_port()),
            (Engine::Redis, None) => ("localhost", 6379),
            (_, None) => ("", 0),
        };
        let saved = SavedProfile {
            profile: ConnectionProfile {
                config: ConnectionConfig {
                    name: self.free_name(driver.display_name()),
                    engine: driver.engine,
                    host: host.to_owned(),
                    host_addr: None,
                    port,
                    database: String::new(),
                    user: None,
                    read_only: false,
                    ssl_mode: SslMode::default(),
                },
                password: None,
                application_name: None,
                ssh: None,
            },
            storage: PasswordStorage::Keychain,
            ai_access: AiAccess::Off,
        };
        self.push(None, Some(saved), SourceLabel::default())
    }

    /// Replaces the data source. The editor owns the secret references: a `password`
    /// of `Some` only says that the data source uses one, whatever it refers to.
    pub fn edit(&mut self, id: SourceId, mut saved: SavedProfile) -> Result<(), EditError> {
        let index = self.index(id)?;
        let name = &saved.profile.config.name;
        if self
            .sources()
            .any(|(other, taken)| other != id && taken.profile.config.name == *name)
        {
            return Err(EditError::NameTaken(name.clone()));
        }
        // It is never saved, so keeping it would leave a change that applying cannot write.
        saved.profile.config.host_addr = None;
        if saved.profile.password.is_some() {
            saved.profile.password = Some(self.reference(index));
        } else {
            self.sources[index].password = None;
        }
        self.sources[index].draft = Some(saved);
        Ok(())
    }

    pub fn set_label(&mut self, id: SourceId, label: SourceLabel) -> Result<(), EditError> {
        let index = self.index(id)?;
        self.sources[index].label = label;
        Ok(())
    }

    /// Lists the data source where `other` is, and moves `other` and what is between
    /// them one place.
    pub fn move_to(&mut self, id: SourceId, other: SourceId) -> Result<(), EditError> {
        let (from, to) = (self.index(id)?, self.index(other)?);
        let moved = self.sources.remove(from);
        self.sources.insert(to, moved);
        Ok(())
    }

    pub fn rename(&mut self, id: SourceId, name: &str) -> Result<(), EditError> {
        let mut saved = self.get(id).ok_or(EditError::UnknownSource)?.clone();
        saved.profile.config.name = name.to_owned();
        self.edit(id, saved)
    }

    /// Gives the data source a password, kept as its [`PasswordStorage`] says once
    /// applied.
    pub fn set_password(&mut self, id: SourceId, password: Secret) -> Result<(), EditError> {
        let index = self.index(id)?;
        let reference = self.reference(index);
        let source = &mut self.sources[index];
        if let Some(draft) = &mut source.draft {
            draft.profile.password = Some(reference);
            source.password = Some(password);
        }
        Ok(())
    }

    /// Takes back a password given and not yet applied: the saved one, if any, stays.
    pub fn unset_password(&mut self, id: SourceId) -> Result<(), EditError> {
        let index = self.index(id)?;
        let source = &self.sources[index];
        if source.password.is_none() {
            return Ok(());
        }
        let saved = source.stored.as_ref().or_else(|| self.original(source));
        let used = saved.is_some_and(|saved| saved.profile.password.is_some());
        let reference = used.then(|| self.reference(index));
        let source = &mut self.sources[index];
        if let Some(draft) = &mut source.draft {
            draft.profile.password = reference;
            source.password = None;
        }
        Ok(())
    }

    /// Takes a storage mode that was written to the store by other means, as if loaded
    /// with it. Everything else that is unsaved stays so.
    pub fn storage_written(&mut self, name: &str, storage: PasswordStorage) {
        for source in &mut self.sources {
            let Some(stored) = &mut source.stored else {
                continue;
            };
            if stored.profile.config.name == name {
                stored.storage = storage;
                if let Some(draft) = &mut source.draft {
                    draft.storage = storage;
                }
            }
        }
    }

    /// Adds a copy under a name and a secret reference of its own, with the password.
    pub fn duplicate(&mut self, id: SourceId) -> Result<SourceId, EditError> {
        let source = &self.sources[self.index(id)?];
        let original = source.draft.as_ref().ok_or(EditError::UnknownSource)?;
        let name = self.free_name(original.profile.config.name.clone());
        let mut copy = original.copy_as(&name, new_secret_ref());
        copy.ai_access = AiAccess::Off;
        let password = source.password.clone();
        let copy_of = source.stored.as_ref().map(|_| id).or(source.copy_of);
        let label = source.label;

        let copy = self.push(None, Some(copy), label);
        if let Some(added) = self.sources.last_mut() {
            added.password = password;
            added.copy_of = copy_of;
        }
        Ok(copy)
    }

    pub fn delete(&mut self, id: SourceId) -> Result<(), EditError> {
        let index = self.index(id)?;
        let source = &mut self.sources[index];
        if source.stored.is_none() {
            self.sources.remove(index);
        } else {
            source.draft = None;
            source.password = None;
        }
        Ok(())
    }

    /// Where the listed data source `id` is.
    fn index(&self, id: SourceId) -> Result<usize, EditError> {
        self.sources
            .iter()
            .position(|source| source.id == id && source.draft.is_some())
            .ok_or(EditError::UnknownSource)
    }

    /// The reference the data source at `index` has, or had when saved, or a new one.
    fn reference(&self, index: usize) -> SecretRef {
        let source = &self.sources[index];
        [&source.draft, &source.stored]
            .into_iter()
            .flatten()
            .find_map(|saved| saved.profile.password.clone())
            .unwrap_or_else(new_secret_ref)
    }

    fn free_name(&self, name: String) -> String {
        let taken: Vec<_> = self
            .sources()
            .map(|(_, saved)| saved.profile.config.name.as_str())
            .collect();
        free_name(name, &taken)
    }
}

/// A reference no other data source has: secrets outlive the process, so it is told
/// apart by when and by which process it was made.
pub(super) fn new_secret_ref() -> SecretRef {
    static MADE: AtomicU64 = AtomicU64::new(0);

    // A clock set before 1970 still leaves the process and the count.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    SecretRef::new(format!(
        "data-source-{now:x}-{:x}-{:x}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    ))
}

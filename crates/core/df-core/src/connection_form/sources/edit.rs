//! The changes the dialog makes to the working list. Nothing here touches the store.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{Secret, SecretRef};

use super::{DataSourceEditor, Source, SourceId};
use crate::connection::{
    AiAccess, BundledDriver, ConnectionProfile, PasswordStorage, SavedProfile, SourceLabel,
    is_same_server,
};
use crate::connection_form::{default_port, default_ssl_mode, free_name};
use crate::ddl_source::DdlSource;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("there is already a connection called `{0}`")]
    NameTaken(String),
    #[error("Name required")]
    NameRequired,
    #[error("Not a host name")]
    NotAHost,
    #[error("a server needs a host")]
    HostRequired,
    #[error("SQLite needs the database file")]
    FileRequired,
    #[error("that data source is no longer in the list")]
    UnknownSource,
}

impl DataSourceEditor {
    /// Adds a data source for the engine's local server, without a password, under a
    /// name after the engine that no other has.
    pub fn create(&mut self, driver: BundledDriver) -> SourceId {
        let (host, port) = default_port(driver.engine).map_or(("", 0), |port| ("localhost", port));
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
                    ssl_mode: default_ssl_mode(driver.engine, host),
                    properties: Vec::new(),
                    trusted_certificate: None,
                },
                password: None,
                application_name: None,
                ssh: None,
                ddl: None,
            },
            storage: PasswordStorage::Keychain,
            ai_access: AiAccess::Off,
        };
        let id = self.push(None, Some(saved), SourceLabel::default());
        if let Some(added) = self.sources.last_mut() {
            added.default_ssl_mode = true;
        }
        id
    }

    /// Adds a DDL data source with no files yet. PostgreSQL's is the only dialect read.
    pub fn create_ddl(&mut self) -> SourceId {
        let saved = SavedProfile {
            profile: ConnectionProfile {
                config: ConnectionConfig {
                    name: self.free_name("DDL".to_owned()),
                    engine: Engine::Postgres,
                    host: String::new(),
                    host_addr: None,
                    port: 0,
                    database: String::new(),
                    user: None,
                    read_only: false,
                    ssl_mode: SslMode::default(),
                    properties: Vec::new(),
                    trusted_certificate: None,
                },
                password: None,
                application_name: None,
                ssh: None,
                ddl: Some(DdlSource::default()),
            },
            storage: PasswordStorage::Never,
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
        self.settle_ssl_mode(index, &mut saved.profile.config);
        // The certificate trusted is the other server's.
        let draft = self.sources[index].draft.as_ref();
        if draft.is_some_and(|draft| !is_same_server(&draft.profile.config, &saved.profile.config))
        {
            saved.profile.config.trusted_certificate = None;
        }
        if saved.profile.password.is_some() {
            saved.profile.password = Some(self.reference(index));
        } else {
            self.sources[index].password = None;
        }
        let old_name = self.sources[index]
            .draft
            .as_ref()
            .map(|draft| draft.profile.config.name.clone());
        let new_name = saved.profile.config.name.clone();
        self.sources[index].draft = Some(saved);
        if let Some(old_name) = old_name.filter(|old| *old != new_name) {
            self.retarget_mappings(&old_name, Some(&new_name));
        }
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
        if name.trim().is_empty() {
            return Err(EditError::NameRequired);
        }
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
        if self.sources[index].password.take().is_some() {
            self.settle_password(index);
        }
        Ok(())
    }

    /// Keeps the password as `storage` says once applied. One that is not kept for good is
    /// asked for, so the data source uses one from then on.
    pub fn set_storage(&mut self, id: SourceId, storage: PasswordStorage) -> Result<(), EditError> {
        let index = self.index(id)?;
        if let Some(draft) = &mut self.sources[index].draft {
            draft.storage = storage;
        }
        self.settle_password(index);
        Ok(())
    }

    /// Sets the SSL mode picked for the data source. `None` is the default for its host,
    /// which it follows until one is picked.
    pub fn set_ssl_mode(&mut self, id: SourceId, mode: Option<SslMode>) -> Result<(), EditError> {
        let index = self.index(id)?;
        let source = &mut self.sources[index];
        source.default_ssl_mode = mode.is_none();
        if let Some(draft) = &mut source.draft {
            let config = &mut draft.profile.config;
            config.ssl_mode = mode.unwrap_or_else(|| default_ssl_mode(config.engine, &config.host));
        }
        Ok(())
    }

    /// Whether the data source is to keep for good a password that was never given to keep.
    pub fn lacks_password(&self, id: SourceId) -> bool {
        let Some(source) = self.sources.iter().find(|source| source.id == id) else {
            return false;
        };
        let kept = |saved: &SavedProfile| {
            saved.profile.password.is_some() && saved.storage == PasswordStorage::Keychain
        };
        source.password.is_none()
            && source.draft.as_ref().is_some_and(kept)
            && !self.saved(source).is_some_and(kept)
    }

    /// Goes back to what the store holds of the data source, which leaves the list when
    /// that is nothing.
    pub fn revert(&mut self, id: SourceId) -> Result<(), EditError> {
        let index = self.index(id)?;
        let Some(stored) = self.sources[index].stored.clone() else {
            return self.delete(id);
        };
        // Through an edit, for the mappings that follow its name.
        self.edit(id, stored.clone())?;
        let source = &mut self.sources[index];
        source.draft = Some(stored);
        source.label = source.stored_label;
        source.password = None;
        source.default_ssl_mode = false;
        Ok(())
    }

    /// Takes a storage mode that was written to the store by other means, as if loaded
    /// with it. Everything else that is unsaved stays so.
    pub fn storage_written(&mut self, name: &str, storage: PasswordStorage) {
        if let Some((stored, draft)) = self.written(name) {
            stored.storage = storage;
            if let Some(draft) = draft {
                draft.storage = storage;
            }
        }
    }

    /// [`Self::storage_written`], for a certificate the user trusted while connecting. A
    /// draft that connects elsewhere by now does not take it.
    pub fn certificate_written(&mut self, name: &str, pem: &str) {
        if let Some((stored, draft)) = self.written(name) {
            let stored = &mut stored.profile.config;
            stored.trusted_certificate = Some(pem.to_owned());
            let draft = draft.as_mut().map(|draft| &mut draft.profile.config);
            if let Some(draft) = draft.filter(|draft| is_same_server(draft, stored)) {
                draft.trusted_certificate = Some(pem.to_owned());
            }
        }
    }

    /// The data source saved as `name`, as the store has it and as edited.
    fn written(&mut self, name: &str) -> Option<(&mut SavedProfile, &mut Option<SavedProfile>)> {
        self.sources.iter_mut().find_map(|source| {
            let stored = source.stored.as_mut()?;
            (stored.profile.config.name == name).then_some((stored, &mut source.draft))
        })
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
        let default_ssl_mode = source.default_ssl_mode;

        let copy = self.push(None, Some(copy), label);
        if let Some(added) = self.sources.last_mut() {
            added.password = password;
            added.default_ssl_mode = default_ssl_mode;
            added.copy_of = copy_of;
        }
        Ok(copy)
    }

    /// What to ask before deleting a DDL data source that is mapped, naming the
    /// mappings; `None` when nothing needs asking.
    pub fn removal_confirmation(&self, id: SourceId) -> Option<String> {
        let saved = self.get(id)?;
        let mappings = &saved.profile.ddl.as_ref()?.mappings;
        let named: Vec<String> = mappings
            .iter()
            .map(|m| format!("{} ({})", m.data_source, m.schema))
            .collect();
        (!named.is_empty()).then(|| {
            format!(
                "Delete {}? It is mapped to {}.",
                saved.profile.config.name,
                named.join(", ")
            )
        })
    }

    pub fn delete(&mut self, id: SourceId) -> Result<(), EditError> {
        let index = self.index(id)?;
        if let Some(draft) = &self.sources[index].draft {
            let name = draft.profile.config.name.clone();
            self.retarget_mappings(&name, None);
        }
        let source = &mut self.sources[index];
        if source.stored.is_none() {
            self.sources.remove(index);
        } else {
            source.draft = None;
            source.password = None;
        }
        Ok(())
    }

    fn retarget_mappings(&mut self, name: &str, new_name: Option<&str>) {
        let drafts = self.sources.iter_mut().filter_map(|s| s.draft.as_mut());
        for ddl in drafts.filter_map(|draft| draft.profile.ddl.as_mut()) {
            ddl.retarget(name, new_name);
        }
    }

    /// Where the listed data source `id` is.
    fn index(&self, id: SourceId) -> Result<usize, EditError> {
        self.sources
            .iter()
            .position(|source| source.id == id && source.draft.is_some())
            .ok_or(EditError::UnknownSource)
    }

    /// What the store holds of `source`, or of the data source it is an unwritten copy of.
    fn saved<'a>(&'a self, source: &'a Source) -> Option<&'a SavedProfile> {
        source.stored.as_ref().or_else(|| self.original(source))
    }

    /// Has the mode of an edited data source follow its host, unless the edit or the user
    /// picked one. Another engine has modes of its own, so it starts from its default.
    fn settle_ssl_mode(&mut self, index: usize, edited: &mut ConnectionConfig) {
        let source = &mut self.sources[index];
        if let Some(draft) = &source.draft {
            let before = &draft.profile.config;
            if edited.ssl_mode != before.ssl_mode {
                source.default_ssl_mode = false;
            } else if edited.engine != before.engine {
                source.default_ssl_mode = true;
            }
        }
        if source.default_ssl_mode {
            edited.ssl_mode = default_ssl_mode(edited.engine, &edited.host);
        }
    }

    /// Says whether the data source at `index` uses a password: one was given or saved, or
    /// it is to be asked for.
    fn settle_password(&mut self, index: usize) {
        let source = &self.sources[index];
        let saved = self.saved(source);
        let asks = source
            .draft
            .as_ref()
            .is_some_and(|draft| draft.storage != PasswordStorage::Keychain);
        let used = asks
            || source.password.is_some()
            || saved.is_some_and(|saved| saved.profile.password.is_some());
        let reference = used.then(|| self.reference(index));
        if let Some(draft) = &mut self.sources[index].draft {
            draft.profile.password = reference;
        }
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

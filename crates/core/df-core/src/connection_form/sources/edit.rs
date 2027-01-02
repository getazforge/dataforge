//! The changes the dialog makes to the working list. Nothing here touches the store.

use df_driver_api::{ConnectionConfig, Engine, SslMode};

use super::secrets::new_secret_ref;
use super::{DataSourceEditor, SourceId};
use crate::connection::{
    AiAccess, BundledDriver, ConnectionProfile, KeptSecret, PasswordStorage, SavedProfile,
    SecretKind, SourceLabel, is_same_server,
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

    /// Replaces the data source. The editor owns the secret references: one that is
    /// `Some` only says that the data source uses that secret, whatever it refers to.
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
        for kind in SecretKind::ALL {
            if let Some(kept) = saved.secret(kind) {
                let reference = self.reference(index, kind);
                saved.set_secret(kind, Some(KeptSecret { reference, ..kept }));
            } else {
                self.sources[index].given.remove(&kind);
            }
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
        source.given.clear();
        source.default_ssl_mode = false;
        Ok(())
    }

    /// Takes a certificate the user trusted while connecting, which is in the store, as if
    /// loaded with it. A draft that connects elsewhere by now does not take it.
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
    pub(super) fn written(
        &mut self,
        name: &str,
    ) -> Option<(&mut SavedProfile, &mut Option<SavedProfile>)> {
        self.sources.iter_mut().find_map(|source| {
            let stored = source.stored.as_mut()?;
            (stored.profile.config.name == name).then_some((stored, &mut source.draft))
        })
    }

    /// Adds a copy under a name and secret references of its own, with the secrets.
    pub fn duplicate(&mut self, id: SourceId) -> Result<SourceId, EditError> {
        let source = &self.sources[self.index(id)?];
        let original = source.draft.as_ref().ok_or(EditError::UnknownSource)?;
        let name = self.free_name(original.profile.config.name.clone());
        let mut copy = original.copy_as(&name, new_secret_ref());
        copy.ai_access = AiAccess::Off;
        let given = source.given.clone();
        let copy_of = source.stored.as_ref().map(|_| id).or(source.copy_of);
        let label = source.label;
        let default_ssl_mode = source.default_ssl_mode;

        let copy = self.push(None, Some(copy), label);
        if let Some(added) = self.sources.last_mut() {
            added.given = given;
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
            source.given.clear();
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
    pub(super) fn index(&self, id: SourceId) -> Result<usize, EditError> {
        self.sources
            .iter()
            .position(|source| source.id == id && source.draft.is_some())
            .ok_or(EditError::UnknownSource)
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

    fn free_name(&self, name: String) -> String {
        let taken: Vec<_> = self
            .sources()
            .map(|(_, saved)| saved.profile.config.name.as_str())
            .collect();
        free_name(name, &taken)
    }
}

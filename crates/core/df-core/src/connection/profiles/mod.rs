//! Saved connection profiles and where each one's password is remembered. A profile
//! file holds the configuration and the secret reference, never the password (P-06).

mod file;
#[cfg(test)]
mod fixture;
mod label;
mod manage;
mod secrets;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use forge_secrets::{MemoryStore, Secret, SecretError, SecretStore};
use serde::{Deserialize, Serialize};

use super::ConnectionProfile;
use super::secrets::{GivenSecrets, KeptSecret, SecretKind};
#[cfg(test)]
pub(crate) use fixture::{Fixture, Locked};
pub(crate) use label::Listing;
pub use label::{Environment, SourceColor, SourceLabel};

/// How long a secret of a profile is remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasswordStorage {
    /// Asked on every connect, never kept.
    Never,
    /// Kept in memory until the process ends.
    Session,
    /// Kept in the secret store, under the secret's reference.
    Keychain,
}

/// What an AI assistant may do with a data source through `dataforge-mcp`. Only the user
/// sets it, in the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAccess {
    /// The assistant is not told that the data source exists.
    #[default]
    Off,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedProfile {
    /// Its `password` reference belongs to this profile alone.
    pub profile: ConnectionProfile,
    /// Of the database's password; the bastion's secret has its own.
    pub storage: PasswordStorage,
    pub ai_access: AiAccess,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is not a valid connection profile: {source}", path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("there is no connection called `{0}`")]
    NotFound(String),
    #[error("there is already a connection called `{0}`")]
    NameTaken(String),
    #[error("the copy of connection `{0}` needs a secret reference of its own")]
    SharedSecretReference(String),
    #[error("connection `{0}` has another host or port now")]
    ServerChanged(String),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("no password for connection `{0}`")]
    MissingPassword(String),
    #[error("no {kind} for connection `{connection}`")]
    MissingSshSecret {
        kind: SecretKind,
        connection: String,
    },
    #[error("connection `{0}` was given a password but has no secret reference")]
    NoSecretReference(String),
}

impl ProfileError {
    pub(super) fn missing(kind: SecretKind, connection: &str) -> Self {
        let connection = connection.to_owned();
        match kind {
            SecretKind::Password => Self::MissingPassword(connection),
            kind => Self::MissingSshSecret { kind, connection },
        }
    }
}

/// The profiles under one configuration directory, one file per connection name, and
/// the passwords that go with them.
#[derive(Debug)]
pub struct ProfileStore {
    directory: PathBuf,
    keychain: Arc<dyn SecretStore>,
    session: MemoryStore,
}

impl ProfileStore {
    /// The profiles of the DataForge configuration folder `config_dir`.
    pub fn in_config_dir(config_dir: &std::path::Path, keychain: Arc<dyn SecretStore>) -> Self {
        Self::new(config_dir.join("profiles"), keychain)
    }

    pub fn new(directory: impl Into<PathBuf>, keychain: Arc<dyn SecretStore>) -> Self {
        Self {
            directory: directory.into(),
            keychain,
            session: MemoryStore::default(),
        }
    }

    /// Writes the profile, replacing one of the same name, and puts its password where
    /// the storage mode says. With no `password`, the one already remembered follows the
    /// profile to its new mode, as the bastion's secret always does. Its label and its
    /// place in the list stay.
    pub fn save(&self, saved: &SavedProfile, password: Option<Secret>) -> Result<(), ProfileError> {
        let given = password.map(|password| (SecretKind::Password, password));
        self.save_listed(saved, given.into_iter().collect(), |listing| listing)
    }

    /// [`Self::save`] with any of the secrets, and with what `listing` makes of the label
    /// and place the profile had.
    pub(crate) fn save_listed(
        &self,
        saved: &SavedProfile,
        mut given: GivenSecrets,
        listing: impl FnOnce(Listing) -> Listing,
    ) -> Result<(), ProfileError> {
        let name = &saved.profile.config.name;
        let path = file::path(&self.directory, name);
        // A file that cannot be read is replaced all the same.
        let (previous, listed) = match file::read(&path) {
            Ok((old, listed)) => (Some(old), listed),
            Err(_) => Default::default(),
        };
        let previous = |kind| previous.as_ref().and_then(|old| old.secret(kind));
        let mut secrets = Vec::new();
        for kind in SecretKind::ALL {
            match (saved.secret(kind), given.remove(&kind)) {
                (None, Some(_)) => return Err(ProfileError::NoSecretReference(name.clone())),
                (None, None) => {}
                (Some(kept), Some(secret)) => secrets.push((kept, Some(secret))),
                (Some(kept), None) => {
                    let mut secret = self.remembered(&kept.reference)?;
                    if let (None, Some(old)) = (&secret, previous(kind)) {
                        secret = self.remembered(&old.reference)?;
                    }
                    secrets.push((kept, secret));
                }
            }
        }

        // The secret store is filled before the file points to it and emptied after the
        // file stops doing so: a crash in between never loses the old profile's secrets.
        for (kept, secret) in &secrets {
            if let (PasswordStorage::Keychain, Some(secret)) = (kept.storage, secret) {
                self.keychain.set(&kept.reference, secret.clone())?;
            }
        }
        file::write(&path, saved, listing(listed))?;
        for old in SecretKind::ALL.into_iter().filter_map(previous) {
            if secrets
                .iter()
                .all(|(kept, _)| kept.reference != old.reference)
            {
                self.forget(&old.reference)?;
            }
        }
        for (kept, secret) in secrets {
            self.settle(&kept, secret)?;
        }
        Ok(())
    }

    /// Leaves the secret only where its storage mode says; the keychain has it already.
    fn settle(&self, kept: &KeptSecret, secret: Option<Secret>) -> Result<(), SecretError> {
        let KeptSecret { reference, storage } = kept;
        match storage {
            PasswordStorage::Never => self.forget(reference),
            PasswordStorage::Session => {
                if let Some(secret) = secret {
                    self.session.set(reference, secret)?;
                }
                self.keychain.delete(reference)
            }
            PasswordStorage::Keychain => self.session.delete(reference),
        }
    }

    pub fn load(&self, name: &str) -> Result<SavedProfile, ProfileError> {
        let (saved, _) = file::read(&file::path(&self.directory, name))?;
        Ok(saved)
    }

    /// Every saved profile, in the order they were given, then by name. A directory that
    /// does not exist yet has none.
    pub fn load_all(&self) -> Result<Vec<SavedProfile>, ProfileError> {
        let listed = self.load_listed()?;
        Ok(listed.into_iter().map(|(saved, _)| saved).collect())
    }

    /// [`Self::load_all`], with the label of each.
    pub fn load_listed(&self) -> Result<Vec<(SavedProfile, SourceLabel)>, ProfileError> {
        let mut profiles = file::list(&self.directory)?
            .iter()
            .map(|path| file::read(path))
            .collect::<Result<Vec<_>, _>>()?;
        profiles.sort_by(|(a, a_listing), (b, b_listing)| {
            a_listing
                .sort_key()
                .cmp(&b_listing.sort_key())
                .then_with(|| a.profile.config.name.cmp(&b.profile.config.name))
        });
        let labelled = |(saved, listing): (SavedProfile, Listing)| (saved, listing.label);
        Ok(profiles.into_iter().map(labelled).collect())
    }
}

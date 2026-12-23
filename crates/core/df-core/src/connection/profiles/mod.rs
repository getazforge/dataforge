//! Saved connection profiles and where each one's password is remembered. A profile
//! file holds the configuration and the secret reference, never the password (P-06).

mod file;
#[cfg(test)]
mod fixture;
mod manage;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use forge_secrets::{MemoryStore, Secret, SecretError, SecretRef, SecretStore};
use serde::{Deserialize, Serialize};

use super::ConnectionProfile;
use crate::CoreError;
#[cfg(test)]
pub(crate) use fixture::Fixture;

/// How long a profile's password is remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasswordStorage {
    /// Asked on every connect, never kept.
    Never,
    /// Kept in memory until the process ends.
    Session,
    /// Kept in the secret store, under the profile's [`SecretRef`].
    Keychain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedProfile {
    /// Its `password` reference belongs to this profile alone.
    pub profile: ConnectionProfile,
    pub storage: PasswordStorage,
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
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("no password for connection `{0}`")]
    MissingPassword(String),
    #[error("connection `{0}` was given a password but has no secret reference")]
    NoSecretReference(String),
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
    pub fn new(directory: impl Into<PathBuf>, keychain: Arc<dyn SecretStore>) -> Self {
        Self {
            directory: directory.into(),
            keychain,
            session: MemoryStore::default(),
        }
    }

    /// Writes the profile, replacing one of the same name, and puts its password where
    /// the storage mode says. With no `password`, the one already remembered follows the
    /// profile to its new mode.
    pub fn save(&self, saved: &SavedProfile, password: Option<Secret>) -> Result<(), ProfileError> {
        let name = &saved.profile.config.name;
        let path = file::path(&self.directory, name);
        // A file that cannot be read is replaced all the same.
        let previous = file::read(&path).ok().and_then(|old| old.profile.password);
        let reference = saved.profile.password.as_ref();
        let password = match (reference, password) {
            (None, Some(_)) => return Err(ProfileError::NoSecretReference(name.clone())),
            (None, None) => None,
            (Some(_), Some(password)) => Some(password),
            (Some(reference), None) => match self.remembered(reference)? {
                Some(password) => Some(password),
                None => match &previous {
                    Some(previous) => self.remembered(previous)?,
                    None => None,
                },
            },
        };

        // The secret store is filled before the file points to it and emptied after the
        // file stops doing so: a crash in between never loses the old profile's password.
        if let (PasswordStorage::Keychain, Some(reference), Some(password)) =
            (saved.storage, reference, &password)
        {
            self.keychain.set(reference, password.clone())?;
        }
        file::write(&path, saved)?;
        if let Some(previous) = previous.as_ref().filter(|old| Some(*old) != reference) {
            self.forget(previous)?;
        }
        let Some(reference) = reference else {
            return Ok(());
        };
        match saved.storage {
            PasswordStorage::Never => self.forget(reference)?,
            PasswordStorage::Session => {
                if let Some(password) = password {
                    self.session.set(reference, password)?;
                }
                self.keychain.delete(reference)?;
            }
            PasswordStorage::Keychain => self.session.delete(reference)?,
        }
        Ok(())
    }

    pub fn load(&self, name: &str) -> Result<SavedProfile, ProfileError> {
        file::read(&file::path(&self.directory, name))
    }

    /// Every saved profile, by name. A directory that does not exist yet has none.
    pub fn load_all(&self) -> Result<Vec<SavedProfile>, ProfileError> {
        let mut profiles = file::list(&self.directory)?
            .iter()
            .map(|path| file::read(path))
            .collect::<Result<Vec<_>, _>>()?;
        profiles.sort_by(|a, b| a.profile.config.name.cmp(&b.profile.config.name));
        Ok(profiles)
    }

    /// The password to connect with, or `None` for a profile that uses none. `prompt`
    /// asks the user: on every call with [`PasswordStorage::Never`], once per process
    /// with [`PasswordStorage::Session`], never with [`PasswordStorage::Keychain`]. It
    /// returns `None` when the user cancels.
    pub fn password(
        &self,
        saved: &SavedProfile,
        prompt: impl FnOnce(&ConnectionProfile) -> Option<Secret>,
    ) -> Result<Option<Secret>, ProfileError> {
        let Some(reference) = &saved.profile.password else {
            return Ok(None);
        };
        let missing = || ProfileError::MissingPassword(saved.profile.config.name.clone());
        let password = match saved.storage {
            PasswordStorage::Never => prompt(&saved.profile).ok_or_else(missing)?,
            PasswordStorage::Session => match self.session.get(reference)? {
                Some(password) => password,
                None => {
                    let password = prompt(&saved.profile).ok_or_else(missing)?;
                    self.session.set(reference, password.clone())?;
                    password
                }
            },
            PasswordStorage::Keychain => self.keychain.get(reference)?.ok_or_else(missing)?,
        };
        Ok(Some(password))
    }

    /// Runs `connect` with a store that holds only this profile's password, for
    /// [`open_session`](super::open_session), [`test_connection`](super::test_connection),
    /// [`dump`](crate::dump::dump) and [`restore`](crate::dump::restore). The password is
    /// the one [`Self::password`] gives. One the server rejects is not kept for the
    /// session, so the next call asks again.
    pub async fn with_password<T>(
        &self,
        saved: &SavedProfile,
        prompt: impl FnOnce(&ConnectionProfile) -> Option<Secret>,
        connect: impl AsyncFnOnce(MemoryStore) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let secrets = MemoryStore::default();
        let reference = saved.profile.password.as_ref();
        if let (Some(reference), Some(password)) = (reference, self.password(saved, prompt)?) {
            secrets.set(reference, password)?;
        }
        let result = connect(secrets).await;
        if let (Some(reference), Err(error)) = (reference, &result)
            && password_rejected(error)
        {
            self.session.delete(reference)?;
        }
        result
    }

    fn remembered(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError> {
        match self.session.get(reference)? {
            Some(password) => Ok(Some(password)),
            None => self.keychain.get(reference),
        }
    }

    fn forget(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.session.delete(reference)?;
        self.keychain.delete(reference)
    }
}

/// Whether the server refused who is connecting: SQLSTATE class 28.
fn password_rejected(error: &CoreError) -> bool {
    error
        .driver_error()
        .and_then(|driver| driver.code.as_deref())
        .is_some_and(|code| code.starts_with("28"))
}

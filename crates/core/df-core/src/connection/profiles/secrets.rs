//! What the store gives a connection to connect with.

use forge_secrets::{MemoryStore, Secret, SecretError, SecretRef, SecretStore};
use forge_ssh::SshError;

use super::{PasswordStorage, ProfileError, ProfileStore, SavedProfile};
use crate::CoreError;
use crate::connection::secrets::{Asked, SecretKind};

impl ProfileStore {
    /// The database's password; see [`Self::secret`].
    pub fn password(
        &self,
        saved: &SavedProfile,
        prompt: impl FnOnce(&Asked<'_>) -> Option<Secret>,
    ) -> Result<Option<Secret>, ProfileError> {
        self.secret(saved, SecretKind::Password, prompt)
    }

    /// The secret of that kind to connect with, or `None` for a profile that uses none.
    /// `prompt` asks the user: on every call with [`PasswordStorage::Never`], once per
    /// process with [`PasswordStorage::Session`], never with
    /// [`PasswordStorage::Keychain`]. It returns `None` when the user cancels.
    pub fn secret(
        &self,
        saved: &SavedProfile,
        kind: SecretKind,
        prompt: impl FnOnce(&Asked<'_>) -> Option<Secret>,
    ) -> Result<Option<Secret>, ProfileError> {
        let Some(kept) = saved.secret(kind) else {
            return Ok(None);
        };
        let connection = saved.profile.config.name.as_str();
        let missing = || ProfileError::missing(kind, connection);
        let ask = || prompt(&Asked { kind, connection }).ok_or_else(missing);
        let secret = match kept.storage {
            PasswordStorage::Never => ask()?,
            PasswordStorage::Session => match self.session.get(&kept.reference)? {
                Some(secret) => secret,
                None => {
                    let secret = ask()?;
                    self.session.set(&kept.reference, secret.clone())?;
                    secret
                }
            },
            PasswordStorage::Keychain => self.keychain.get(&kept.reference)?.ok_or_else(missing)?,
        };
        Ok(Some(secret))
    }

    /// The secrets [`Self::secret`] would ask the user for now. The keychain, which is slow
    /// to read, never leads to a question and is not read.
    pub fn to_ask(&self, saved: &SavedProfile) -> Vec<SecretKind> {
        let asks = |kind: &SecretKind| {
            saved.secret(*kind).is_some_and(|kept| match kept.storage {
                PasswordStorage::Never => true,
                // Connecting reports what fails.
                PasswordStorage::Session => matches!(self.session.get(&kept.reference), Ok(None)),
                PasswordStorage::Keychain => false,
            })
        };
        SecretKind::ALL.into_iter().filter(asks).collect()
    }

    /// Runs `connect` with a store that holds only this profile's secrets, for
    /// [`open_session`](crate::connection::open_session),
    /// [`test_connection`](crate::connection::test_connection),
    /// [`dump`](crate::dump::dump) and [`restore`](crate::dump::restore). The secrets are
    /// those [`Self::secret`] gives. One that is refused is not kept for the session, so
    /// the next call asks again.
    pub async fn with_secrets<T>(
        &self,
        saved: &SavedProfile,
        mut prompt: impl FnMut(&Asked<'_>) -> Option<Secret>,
        connect: impl AsyncFnOnce(MemoryStore) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let secrets = MemoryStore::default();
        for kind in SecretKind::ALL {
            let secret = self.secret(saved, kind, &mut prompt)?;
            if let (Some(kept), Some(secret)) = (saved.secret(kind), secret) {
                secrets.set(&kept.reference, secret)?;
            }
        }
        let result = connect(secrets).await;
        let refused = result.as_ref().err().and_then(refused);
        if let Some(kept) = refused.and_then(|kind| saved.secret(kind)) {
            self.session.delete(&kept.reference)?;
        }
        result
    }

    pub(super) fn remembered(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError> {
        match self.session.get(reference)? {
            Some(secret) => Ok(Some(secret)),
            None => self.keychain.get(reference),
        }
    }

    pub(super) fn forget(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.session.delete(reference)?;
        self.keychain.delete(reference)
    }
}

/// The secret that was wrong, when that is why connecting failed.
fn refused(error: &CoreError) -> Option<SecretKind> {
    match error {
        CoreError::Ssh(SshError::PasswordRejected { .. }) => Some(SecretKind::SshPassword),
        CoreError::Ssh(SshError::WrongPassphrase { .. }) => Some(SecretKind::SshPassphrase),
        // SQLSTATE class 28: the server refused who is connecting.
        _ => error
            .driver_error()
            .and_then(|driver| driver.code.as_deref())
            .filter(|code| code.starts_with("28"))
            .map(|_| SecretKind::Password),
    }
}

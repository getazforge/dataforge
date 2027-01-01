//! The secrets of the data sources being edited: which each one uses, and where it is kept.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use forge_secrets::{Secret, SecretRef};
use forge_ssh::SshConfig;

use super::{DataSourceEditor, EditError, Source, SourceId};
use crate::connection::{KeptSecret, PasswordStorage, SavedProfile, SecretKind, SshTunnel};

impl DataSourceEditor {
    /// Gives the data source a secret, kept as its [`PasswordStorage`] says once applied.
    /// One for a bastion it does not have, or that takes another kind, is dropped.
    pub fn set_secret(
        &mut self,
        id: SourceId,
        kind: SecretKind,
        secret: Secret,
    ) -> Result<(), EditError> {
        let index = self.index(id)?;
        self.sources[index].given.insert(kind, secret);
        self.settle_secret(index, kind, None);
        let source = &mut self.sources[index];
        if source
            .draft
            .as_ref()
            .and_then(|draft| draft.secret(kind))
            .is_none()
        {
            source.given.remove(&kind);
        }
        Ok(())
    }

    /// Takes back a secret given and not yet applied: the saved one, if any, stays.
    pub fn unset_secret(&mut self, id: SourceId, kind: SecretKind) -> Result<(), EditError> {
        let index = self.index(id)?;
        if self.sources[index].given.remove(&kind).is_some() {
            self.settle_secret(index, kind, None);
        }
        Ok(())
    }

    /// Keeps the secret as `storage` says once applied. One that is not kept for good is
    /// asked for, so the data source uses one from then on.
    pub fn set_storage(
        &mut self,
        id: SourceId,
        kind: SecretKind,
        storage: PasswordStorage,
    ) -> Result<(), EditError> {
        let index = self.index(id)?;
        self.settle_secret(index, kind, Some(storage));
        Ok(())
    }

    /// Has the data source go through `server`, or through none. Its secret is the saved
    /// one of the same kind, if any: a passphrase never becomes a password.
    pub fn set_ssh(&mut self, id: SourceId, server: Option<SshConfig>) -> Result<(), EditError> {
        let index = self.index(id)?;
        let tunnel = server.map(SshTunnel::from);
        let kind = tunnel.as_ref().and_then(SshTunnel::secret_kind);
        let source = &mut self.sources[index];
        source.given.retain(|kind, _| *kind == SecretKind::Password);
        if let Some(draft) = &mut source.draft {
            draft.profile.ssh = tunnel;
        }
        if let Some(kind) = kind {
            self.settle_secret(index, kind, None);
        }
        Ok(())
    }

    /// Whether the data source is to keep for good a secret that was never given to keep.
    pub fn lacks_secret(&self, id: SourceId, kind: SecretKind) -> bool {
        let Some(source) = self.sources.iter().find(|source| source.id == id) else {
            return false;
        };
        let kept = |saved: &SavedProfile| {
            let secret = saved.secret(kind);
            secret.is_some_and(|secret| secret.storage == PasswordStorage::Keychain)
        };
        !source.given.contains_key(&kind)
            && source.draft.as_ref().is_some_and(kept)
            && !self.saved(source).is_some_and(kept)
    }

    /// Takes a storage mode of the password that was written to the store by other means, as
    /// if loaded with it. Everything else that is unsaved stays so.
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

    /// What the store holds of `source`, or of the data source it is an unwritten copy of.
    fn saved<'a>(&'a self, source: &'a Source) -> Option<&'a SavedProfile> {
        source.stored.as_ref().or_else(|| self.original(source))
    }

    /// Says whether the data source at `index` uses a secret of that kind: one was given or
    /// saved, it is to be asked for, or the bastion always takes one. With no `storage`, it
    /// is kept as it was.
    fn settle_secret(&mut self, index: usize, kind: SecretKind, storage: Option<PasswordStorage>) {
        let source = &self.sources[index];
        let saved = self.saved(source).and_then(|saved| saved.secret(kind));
        let storage = storage
            .or_else(|| {
                let draft = source.draft.as_ref()?;
                match kind {
                    SecretKind::Password => Some(draft.storage),
                    _ => draft.secret(kind).map(|kept| kept.storage),
                }
            })
            .or(saved.as_ref().map(|kept| kept.storage))
            .unwrap_or(PasswordStorage::Keychain);
        let used = kind == SecretKind::SshPassword
            || storage != PasswordStorage::Keychain
            || source.given.contains_key(&kind)
            || saved.is_some();
        let kept = used.then(|| KeptSecret {
            reference: self.reference(index, kind),
            storage,
        });
        if let Some(draft) = &mut self.sources[index].draft {
            draft.set_secret(kind, kept);
        }
    }

    /// The reference that secret of the data source at `index` has, or had when saved, or a
    /// new one.
    pub(super) fn reference(&self, index: usize, kind: SecretKind) -> SecretRef {
        let source = &self.sources[index];
        [&source.draft, &source.stored]
            .into_iter()
            .flatten()
            .find_map(|saved| saved.secret(kind))
            .map_or_else(new_secret_ref, |kept| kept.reference)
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

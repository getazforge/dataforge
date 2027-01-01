//! A profile store on disk for tests.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use forge_secrets::{MemoryStore, Secret, SecretError, SecretRef, SecretStore};

use super::ProfileStore;

/// A configuration directory that removes itself, and the keychain that outlives the
/// stores opened on it.
pub(crate) struct Fixture {
    pub(crate) directory: PathBuf,
    pub(crate) keychain: Arc<MemoryStore>,
}

impl Fixture {
    pub(crate) fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("df-profiles-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self {
            directory,
            keychain: Arc::default(),
        }
    }

    /// A store as a fresh process would open it: empty session memory.
    pub(crate) fn open(&self) -> ProfileStore {
        ProfileStore::new(&self.directory, self.keychain.clone())
    }

    pub(crate) fn in_keychain(&self, reference: &str) -> Option<String> {
        self.keychain
            .get(&SecretRef::new(reference))
            .unwrap()
            .map(|secret| secret.to_string())
    }

    pub(crate) fn files(&self) -> Vec<String> {
        fs::read_dir(&self.directory)
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

/// A keychain that answers nothing.
#[derive(Debug)]
pub(crate) struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &SecretRef) -> Result<Option<Secret>, SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }

    fn set(&self, _: &SecretRef, _: Secret) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }

    fn delete(&self, _: &SecretRef) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }
}

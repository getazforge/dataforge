//! Secrets are stored behind a [`SecretRef`]; configuration files keep only the reference.
//!
//! [`KeychainStore`] keeps them in the OS keychain. [`MemoryStore`] serves session-only
//! secrets and tests, so no test ever touches a real keychain.

mod keychain;

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

pub use keychain::KeychainStore;

/// A secret value: the memory is wiped when dropped, and `Debug` never prints it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }
}

impl Deref for Secret {
    type Target = String;

    fn deref(&self) -> &String {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Identifies a secret without revealing it. Safe to persist and to log.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SecretRef(String);

impl SecretRef {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn id(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the secret store is unavailable: {0}")]
    Unavailable(String),
    #[error("the secret store failed: {0}")]
    Failed(String),
}

pub trait SecretStore: Send + Sync + fmt::Debug {
    fn get(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError>;
    fn set(&self, reference: &SecretRef, secret: Secret) -> Result<(), SecretError>;
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError>;
}

/// Keeps secrets in process memory only; they are gone when the process exits.
#[derive(Default)]
pub struct MemoryStore {
    secrets: Mutex<HashMap<SecretRef, Secret>>,
}

impl fmt::Debug for MemoryStore {
    // Never print the values.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore").finish_non_exhaustive()
    }
}

impl MemoryStore {
    fn secrets(&self) -> std::sync::MutexGuard<'_, HashMap<SecretRef, Secret>> {
        // A panic while holding the lock cannot leave the map half-updated: every
        // operation is a single insert, remove or lookup.
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError> {
        Ok(self.secrets().get(reference).cloned())
    }

    fn set(&self, reference: &SecretRef, secret: Secret) -> Result<(), SecretError> {
        self.secrets().insert(reference.clone(), secret);
        Ok(())
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.secrets().remove(reference);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_reads_and_deletes_a_secret() {
        let store = MemoryStore::default();
        let reference = SecretRef::new("pg-a");
        store.set(&reference, Secret::new("pw".into())).unwrap();
        assert_eq!(
            store
                .get(&reference)
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("pw")
        );
        store.delete(&reference).unwrap();
        assert!(store.get(&reference).unwrap().is_none());
    }

    #[test]
    fn debug_output_hides_values() {
        let secret = Secret::new("hunter2".into());
        assert_eq!(format!("{:?}", Some(&secret)), "Some(<redacted>)");
        let store = MemoryStore::default();
        store.set(&SecretRef::new("k"), secret).unwrap();
        assert!(!format!("{store:?}").contains("hunter2"));
    }
}

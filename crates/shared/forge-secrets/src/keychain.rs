//! Secrets in the OS keychain: Secret Service, Keychain or Credential Manager.

use keyring::{Entry, Error};
use zeroize::Zeroizing;

use crate::{Secret, SecretError, SecretRef, SecretStore};

/// The secrets one application keeps in the OS keychain, under its service name.
///
/// Every call may block, for as long as the OS takes to ask the user to unlock the
/// keychain.
#[derive(Debug)]
pub struct KeychainStore {
    service: String,
}

impl KeychainStore {
    /// Nothing is opened until a secret is asked for.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, reference: &SecretRef) -> Result<Entry, SecretError> {
        // Why there is no store, which `Entry::new` does not say.
        if let Err(cause) = Entry::store_status() {
            return Err(secret_error(cause));
        }
        Entry::new(&self.service, reference.id()).map_err(|error| secret_error(&error))
    }
}

impl SecretStore for KeychainStore {
    fn get(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError> {
        found(self.entry(reference)?.get_password().map(Zeroizing::new))
    }

    fn set(&self, reference: &SecretRef, secret: Secret) -> Result<(), SecretError> {
        self.entry(reference)?
            .set_password(&secret)
            .map_err(|error| secret_error(&error))
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        found(self.entry(reference)?.delete_credential()).map(|_| ())
    }
}

/// A missing entry is an answer, not a failure.
fn found<T>(result: keyring::Result<T>) -> Result<Option<T>, SecretError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(secret_error(&error)),
    }
}

/// Keeps only the message: `BadEncoding` and `BadDataFormat` carry the secret's bytes,
/// which their `Display` leaves out and their `Debug` does not.
fn secret_error(error: &Error) -> SecretError {
    let message = error.to_string();
    match error {
        Error::PlatformFailure(_) | Error::NoStorageAccess(_) | Error::NoDefaultStore => {
            SecretError::Unavailable(message)
        }
        _ => SecretError::Failed(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_entry_is_no_secret() {
        assert!(matches!(found::<()>(Err(Error::NoEntry)), Ok(None)));
        assert!(matches!(found(Ok(1)), Ok(Some(1))));
    }

    #[test]
    fn a_keychain_that_cannot_be_reached_is_unavailable() {
        for error in [
            Error::PlatformFailure("no bus".into()),
            Error::NoStorageAccess("locked".into()),
            Error::NoDefaultStore,
        ] {
            assert!(matches!(
                found::<()>(Err(error)),
                Err(SecretError::Unavailable(_))
            ));
        }
    }

    #[test]
    fn an_error_never_carries_the_secret() {
        let secret = b"hunter2".to_vec();
        for error in [
            Error::BadEncoding(secret.clone()),
            Error::BadDataFormat(secret, "bad".into()),
        ] {
            let error = secret_error(&error);
            assert!(matches!(error, SecretError::Failed(_)));
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("hunter2"), "{shown}");
            // Nor as the list of bytes that `Debug` would print.
            assert!(!shown.contains("104, 117"), "{shown}");
        }
    }

    /// Writes to, reads from and empties the real keychain of whoever runs it:
    /// `cargo test -p forge-secrets -- --ignored`
    #[test]
    #[ignore = "uses the real OS keychain"]
    fn a_secret_round_trips_through_the_real_keychain() {
        let store = KeychainStore::new("forge-secrets-test");
        let reference = SecretRef::new(format!("round-trip-{}", std::process::id()));
        store.set(&reference, Secret::new("pw".into())).unwrap();
        let read = store.get(&reference);
        store.delete(&reference).unwrap();

        assert_eq!(read.unwrap().as_deref().map(String::as_str), Some("pw"));
        assert!(store.get(&reference).unwrap().is_none());
        store.delete(&reference).unwrap();
    }
}

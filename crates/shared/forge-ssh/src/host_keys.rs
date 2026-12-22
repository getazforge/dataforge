//! Host keys, checked against the application's own known-hosts file. The user's
//! `~/.ssh/known_hosts` is neither read nor written.

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::{Algorithm, HashAlg, PublicKey};

use crate::SshError;

/// A server key seen for the first time, waiting for the user's answer.
#[derive(Debug)]
pub struct UnknownHostKey {
    pub host: String,
    pub port: u16,
    key: PublicKey,
    known_hosts: PathBuf,
}

impl UnknownHostKey {
    /// The SHA-256 fingerprint, as `ssh-keygen -l` prints it.
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.key)
    }

    /// Stores the key in the application's known-hosts file.
    pub fn accept(&self) -> Result<(), SshError> {
        // Another connection may have stored a key since this one was offered.
        match verify(&self.known_hosts, &self.host, self.port, &self.key) {
            Ok(()) => Ok(()),
            Err(SshError::UnknownHostKey(_)) => {
                learn_known_hosts_path(&self.host, self.port, &self.key, &self.known_hosts)
                    .map_err(|err| unreadable(&self.known_hosts, err))
            }
            Err(err) => Err(err),
        }
    }
}

/// Succeeds only when `key` is one stored for the server. A server with stored keys that
/// offers none of them has changed, whatever the algorithm of the new one.
pub(crate) fn verify(
    known_hosts: &Path,
    host: &str,
    port: u16,
    key: &PublicKey,
) -> Result<(), SshError> {
    let stored = stored_keys(known_hosts, host, port)?;
    if stored.iter().any(|k| k.key_data() == key.key_data()) {
        return Ok(());
    }
    Err(match stored.first() {
        Some(old) => SshError::HostKeyChanged {
            host: host.to_owned(),
            port,
            stored: fingerprint(old),
            offered: fingerprint(key),
        },
        None => SshError::UnknownHostKey(Box::new(UnknownHostKey {
            host: host.to_owned(),
            port,
            key: key.clone(),
            known_hosts: known_hosts.to_owned(),
        })),
    })
}

/// `preferred` with the algorithms of the stored keys first, so that a server holding
/// several keys offers the one already accepted.
pub(crate) fn stored_first(
    known_hosts: &Path,
    host: &str,
    port: u16,
    preferred: &[Algorithm],
) -> Result<Vec<Algorithm>, SshError> {
    let stored = stored_keys(known_hosts, host, port)?;
    let mut algorithms = preferred.to_vec();
    algorithms.sort_by_key(|algorithm| {
        !stored.iter().any(|key| match key.algorithm() {
            // One RSA key signs with any of the RSA hashes.
            Algorithm::Rsa { .. } => matches!(algorithm, Algorithm::Rsa { .. }),
            other => other == *algorithm,
        })
    });
    Ok(algorithms)
}

fn stored_keys(known_hosts: &Path, host: &str, port: u16) -> Result<Vec<PublicKey>, SshError> {
    // The parser reads any file it cannot open as empty, which would turn a changed key
    // into an unknown one: only a file that does not exist yet is empty. The path is
    // looked at before it is opened, as Windows can report a directory opened as a file
    // as not found.
    match fs::metadata(known_hosts) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(unreadable(known_hosts, err)),
        Ok(found) if !found.is_file() => return Err(unreadable(known_hosts, "not a file")),
        Ok(_) => {}
    }
    File::open(known_hosts).map_err(|err| unreadable(known_hosts, err))?;
    Ok(known_host_keys_path(host, port, known_hosts)
        .map_err(|err| unreadable(known_hosts, err))?
        .into_iter()
        .map(|(_line, key)| key)
        .collect())
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

fn unreadable(path: &Path, reason: impl ToString) -> SshError {
    SshError::KnownHosts {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Public keys generated for these tests.
    const ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIN02JJW0roYH4RAAubPxS3Lt+j6Gq1OF8JkhKoZBBmTF";
    const OTHER_ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGLrSr2ZmT4MPCByl6PDbRpXtGyhaR7dHHxSQoc+gDsw";
    const ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBKraGcwP3YjAHvdKdX6wQO9pE/shMpp6mbQY/z9ebLLCpPcgXQVzTXVvjdnJsKuGWVygy5sMMXJ7dRVhr3t48CY=";

    fn key(openssh: &str) -> PublicKey {
        PublicKey::from_openssh(openssh).unwrap()
    }

    /// A known-hosts path of the test's own, with no file there yet.
    fn known_hosts(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("forge-ssh-{}-{test}", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    fn accept_first(path: &Path, openssh: &str) {
        match verify(path, "bastion", 2222, &key(openssh)) {
            Err(SshError::UnknownHostKey(unknown)) => unknown.accept().unwrap(),
            other => panic!("expected an unknown key, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_key_is_stored_only_when_accepted() {
        let path = known_hosts("accept");
        let Err(SshError::UnknownHostKey(unknown)) = verify(&path, "bastion", 2222, &key(ED25519))
        else {
            panic!("expected an unknown key");
        };
        assert!(unknown.fingerprint().starts_with("SHA256:"));
        assert!(!path.exists());

        unknown.accept().unwrap();
        unknown.accept().unwrap();

        verify(&path, "bastion", 2222, &key(ED25519)).unwrap();
        let stored = fs::read_to_string(&path).unwrap();
        assert_eq!(stored.trim(), format!("[bastion]:2222 {ED25519}"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_different_key_is_refused_with_both_fingerprints() {
        let path = known_hosts("changed");
        accept_first(&path, ED25519);
        let before = fs::read_to_string(&path).unwrap();

        // Of the same algorithm or of another one.
        for offered in [OTHER_ED25519, ECDSA] {
            match verify(&path, "bastion", 2222, &key(offered)) {
                Err(SshError::HostKeyChanged {
                    stored,
                    offered: seen,
                    ..
                }) => {
                    assert_eq!(stored, fingerprint(&key(ED25519)));
                    assert_eq!(seen, fingerprint(&key(offered)));
                }
                other => panic!("expected a changed key, got {other:?}"),
            }
        }

        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_directory_is_not_an_empty_file() {
        let path = known_hosts("directory");
        let Err(SshError::UnknownHostKey(unknown)) = verify(&path, "bastion", 2222, &key(ED25519))
        else {
            panic!("expected an unknown key");
        };
        fs::create_dir(&path).unwrap();

        // With and without a trailing separator, which the temp directory has on Windows.
        for directory in [path.clone(), path.join("")] {
            let result = verify(&directory, "bastion", 2222, &key(ED25519));
            assert!(
                matches!(result, Err(SshError::KnownHosts { .. })),
                "{result:?}"
            );
        }
        let accepted = unknown.accept();
        assert!(
            matches!(accepted, Err(SshError::KnownHosts { .. })),
            "{accepted:?}"
        );

        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn the_algorithm_of_the_stored_key_is_offered_first() {
        let path = known_hosts("order");
        accept_first(&path, ECDSA);

        let preferred = [Algorithm::Ed25519, key(ECDSA).algorithm()];
        let ordered = stored_first(&path, "bastion", 2222, &preferred).unwrap();

        assert_eq!(ordered, [key(ECDSA).algorithm(), Algorithm::Ed25519]);
        fs::remove_file(path).unwrap();
    }
}

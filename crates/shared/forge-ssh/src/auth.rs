//! Proving who the user is to a bastion whose host key is already checked.

use std::path::Path;
use std::sync::Arc;

use forge_secrets::Secret;
use pkcs8::{EncryptedPrivateKeyInfoRef, SecretDocument};
use russh::client::{Handle, Handler};
use russh::keys::ssh_key::Cipher;
use russh::keys::{Algorithm, Error, HashAlg, PrivateKey, PrivateKeyWithHashAlg};

use crate::agent::{self, Agent};
use crate::{SshAuth, SshConfig, SshError};

/// What an encrypted private key file says of itself, where russh does not.
const ENCRYPTED: [&str; 2] = ["BEGIN ENCRYPTED PRIVATE KEY", "Encryption: aes256-cbc"];

/// What is sent once the host key is known to be the right one.
pub(crate) enum Credential {
    Key(Arc<PrivateKey>),
    Password(Secret),
    Agent(Agent),
}

impl Credential {
    /// Reads the key file, with `secret` as its passphrase, takes `secret` as the password,
    /// or connects to the agent.
    pub(crate) async fn load(config: &SshConfig, secret: Option<Secret>) -> Result<Self, SshError> {
        let path = match &config.auth {
            SshAuth::KeyFile(path) => path.clone(),
            SshAuth::Password => {
                let user = config.user.clone();
                return secret
                    .map(Self::Password)
                    .ok_or(SshError::PasswordNeeded { user });
            }
            SshAuth::Agent => return agent::connect().await.map(Self::Agent),
        };
        // Deriving a key from a passphrase is slow on purpose.
        let loaded = tokio::task::spawn_blocking({
            let path = path.clone();
            move || load_key(&path, secret.as_deref().map(String::as_str))
        });
        match loaded.await {
            Ok(key) => Ok(Self::Key(Arc::new(key?))),
            Err(err) => Err(unusable(&path, err)),
        }
    }

    pub(crate) async fn authenticate<H: Handler>(
        self,
        session: &mut Handle<H>,
        user: &str,
    ) -> Result<(), SshError> {
        let owned = || user.to_owned();
        let (answer, rejected) = match self {
            Self::Key(key) => {
                let hash = match key.algorithm() {
                    Algorithm::Rsa { .. } => Some(rsa_hash(session).await?),
                    _ => None,
                };
                let key = PrivateKeyWithHashAlg::new(key, hash);
                let answer = session.authenticate_publickey(user, key).await?;
                (answer, SshError::KeyRejected { user: owned() })
            }
            Self::Password(password) => {
                let answer = session
                    .authenticate_password(user, password.as_str())
                    .await?;
                (answer, SshError::PasswordRejected { user: owned() })
            }
            Self::Agent(agent) => return agent::sign_in(agent, session, user).await,
        };
        if answer.success() {
            Ok(())
        } else {
            Err(rejected)
        }
    }
}

/// What an RSA key signs with. SHA-1, the protocol's first choice, is never used.
pub(crate) async fn rsa_hash<H: Handler>(session: &Handle<H>) -> Result<HashAlg, SshError> {
    let best = session.best_supported_rsa_hash().await?;
    Ok(best.flatten().unwrap_or(HashAlg::Sha512))
}

fn load_key(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey, SshError> {
    let text = std::fs::read_to_string(path).map_err(|err| unusable(path, err))?;
    // First as it is: a passphrase given for a key without one is no mistake to report.
    let plain = russh::keys::decode_secret_key(&text, None);
    let encrypted = matches!(plain, Err(Error::KeyIsEncrypted))
        || ENCRYPTED.iter().any(|mark| text.contains(mark));
    let path_buf = || path.to_owned();
    let key = match (encrypted, passphrase) {
        (false, _) => plain.map_err(|err| unusable(path, err))?,
        (true, None) => return Err(SshError::PassphraseNeeded { path: path_buf() }),
        // What a wrong passphrase decrypts to fails in as many ways as there are formats.
        (true, Some(passphrase)) => russh::keys::decode_secret_key(&text, Some(passphrase))
            .map_err(|_| match unsupported_encryption(&text) {
                Some(reason) => SshError::UnsupportedKeyEncryption {
                    path: path_buf(),
                    reason,
                },
                None => SshError::WrongPassphrase { path: path_buf() },
            })?,
    };
    match key.algorithm() {
        Algorithm::Ed25519 | Algorithm::Ecdsa { .. } | Algorithm::Rsa { .. } => Ok(key),
        other => Err(unusable(path, format!("{other} keys are not supported"))),
    }
}

/// The encryption an encrypted key says it has, if no passphrase could open it here. russh
/// fails on those as on a wrong passphrase.
fn unsupported_encryption(text: &str) -> Option<String> {
    if text.contains("BEGIN EC PRIVATE KEY") {
        return Some("an ECDSA key in the PEM format".to_owned());
    }
    if let Ok(key) = PrivateKey::from_openssh(text) {
        return (key.cipher() == Cipher::TdesCbc).then(|| key.cipher().to_string());
    }
    let (_, container) = SecretDocument::from_pem(text).ok()?;
    match container.decode_msg::<EncryptedPrivateKeyInfoRef<'_>>() {
        Ok(key) => key.encryption_algorithm.pbes1().map(|_| "PBES1".to_owned()),
        Err(err) => Some(err.to_string()),
    }
}

fn unusable(path: &Path, reason: impl ToString) -> SshError {
    SshError::Key {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

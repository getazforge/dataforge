//! The secrets a connection uses: what each is for, where it is kept and how it is called.

use std::collections::HashMap;
use std::fmt;

use forge_secrets::{Secret, SecretRef};
use forge_ssh::{SshAuth, SshConfig};

use super::{PasswordStorage, SavedProfile};

/// What a secret of a connection is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecretKind {
    /// Of the database's user.
    Password,
    /// Of the bastion's user.
    SshPassword,
    /// Of the key file the bastion's user signs in with.
    SshPassphrase,
}

impl SecretKind {
    pub const ALL: [Self; 3] = [Self::Password, Self::SshPassword, Self::SshPassphrase];

    /// As a title starts.
    pub fn title(self) -> &'static str {
        match self {
            Self::Password => "Password",
            Self::SshPassword => "SSH password",
            Self::SshPassphrase => "SSH passphrase",
        }
    }
}

impl fmt::Display for SecretKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Password => "password",
            other => other.title(),
        })
    }
}

/// Secrets the user gave, by what they are for.
pub type GivenSecrets = HashMap<SecretKind, Secret>;

/// A secret the user is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub kind: SecretKind,
    pub connection: &'a str,
}

/// A secret a profile uses, never the secret itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptSecret {
    /// Belongs to this secret of this profile alone.
    pub reference: SecretRef,
    pub storage: PasswordStorage,
}

/// The bastion a connection goes through, and the password or passphrase it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTunnel {
    pub server: SshConfig,
    /// `None` for a key file without a passphrase, and for the agent.
    pub secret: Option<KeptSecret>,
}

impl SshTunnel {
    /// What its secret is, if it has one. The agent takes none.
    pub fn secret_kind(&self) -> Option<SecretKind> {
        match self.server.auth {
            SshAuth::KeyFile(_) => Some(SecretKind::SshPassphrase),
            SshAuth::Password => Some(SecretKind::SshPassword),
            SshAuth::Agent => None,
        }
    }
}

impl From<SshConfig> for SshTunnel {
    fn from(server: SshConfig) -> Self {
        Self {
            server,
            secret: None,
        }
    }
}

impl SavedProfile {
    /// The secret of that kind, if the profile uses one.
    pub fn secret(&self, kind: SecretKind) -> Option<KeptSecret> {
        if kind == SecretKind::Password {
            let reference = self.profile.password.clone()?;
            let storage = self.storage;
            return Some(KeptSecret { reference, storage });
        }
        let ssh = self.profile.ssh.as_ref()?;
        ssh.secret
            .clone()
            .filter(|_| ssh.secret_kind() == Some(kind))
    }

    /// Has its secret of that kind, if it uses one, kept as `storage` says.
    pub fn set_storage(&mut self, kind: SecretKind, storage: PasswordStorage) {
        if let Some(kept) = self.secret(kind) {
            self.set_secret(kind, Some(KeptSecret { storage, ..kept }));
        }
    }

    /// Has the profile use `kept` as its secret of that kind, or none. Only a bastion that
    /// takes that kind has one for SSH.
    pub(crate) fn set_secret(&mut self, kind: SecretKind, kept: Option<KeptSecret>) {
        if kind != SecretKind::Password {
            let ssh = self.profile.ssh.as_mut();
            if let Some(ssh) = ssh.filter(|ssh| ssh.secret_kind() == Some(kind)) {
                ssh.secret = kept;
            }
            return;
        }
        self.storage = kept
            .as_ref()
            .map_or(PasswordStorage::Keychain, |kept| kept.storage);
        self.profile.password = kept.map(|kept| kept.reference);
    }
}

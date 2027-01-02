//! SSH tunnels: key, password or agent authentication, host keys checked against a known-hosts
//! file the application owns, and a local port forwarded through the bastion.

mod agent;
mod auth;
mod error;
mod host_keys;
#[cfg(test)]
mod tests;
mod tunnel;

use std::path::PathBuf;

pub use error::SshError;
pub use host_keys::UnknownHostKey;
pub use tunnel::Tunnel;

/// The bastion to go through and how to authenticate to it. It never holds a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuth,
    /// The application's own known-hosts file; the only one read or written.
    pub known_hosts: PathBuf,
}

/// How the user proves who they are. The password, or the key's passphrase, is given to
/// [`Tunnel::open`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshAuth {
    /// A private key: ed25519, ECDSA or RSA, the last one only with SHA-2 signatures.
    KeyFile(PathBuf),
    Password,
    /// The keys of the SSH agent that runs for the user.
    Agent,
}

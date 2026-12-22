//! SSH tunnels: key authentication, host keys checked against a known-hosts file the
//! application owns, and a local port forwarded through the bastion.

mod error;
mod host_keys;
mod tunnel;

use std::path::PathBuf;

pub use error::SshError;
pub use host_keys::UnknownHostKey;
pub use tunnel::Tunnel;

/// The bastion to go through and how to authenticate to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// An unencrypted ed25519 private key.
    pub key_file: PathBuf,
    /// The application's own known-hosts file; the only one read or written.
    pub known_hosts: PathBuf,
}

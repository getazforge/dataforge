use std::path::PathBuf;

use crate::UnknownHostKey;

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    /// A decision for the user: [`UnknownHostKey::accept`], then connect again.
    #[error(
        "the host key of {}:{} is unknown: {}",
        .0.host, .0.port, .0.fingerprint()
    )]
    UnknownHostKey(Box<UnknownHostKey>),
    #[error(
        "WARNING: the host key of {host}:{port} has changed, so the connection is blocked. Someone may be intercepting it. Stored: {stored}. Offered: {offered}."
    )]
    HostKeyChanged {
        host: String,
        port: u16,
        /// SHA-256 fingerprints.
        stored: String,
        offered: String,
    },
    #[error("known-hosts file {}: {reason}", path.display())]
    KnownHosts { path: PathBuf, reason: String },
    #[error("SSH key {}: {reason}", path.display())]
    Key { path: PathBuf, reason: String },
    #[error("SSH key {} needs its passphrase", path.display())]
    PassphraseNeeded { path: PathBuf },
    #[error("wrong passphrase for SSH key {}", path.display())]
    WrongPassphrase { path: PathBuf },
    /// No passphrase opens it here, so asking for another is no help.
    #[error("the encryption of SSH key {} is not supported: {reason}", path.display())]
    UnsupportedKeyEncryption { path: PathBuf, reason: String },
    #[error("the SSH server rejected the key for user {user}")]
    KeyRejected { user: String },
    #[error("no SSH password was given for user {user}")]
    PasswordNeeded { user: String },
    #[error("the SSH server rejected the password for user {user}")]
    PasswordRejected { user: String },
    #[error("SSH agent: {reason}")]
    Agent { reason: String },
    #[error("the SSH server took none of the SSH agent's keys for user {user}")]
    AgentRejected { user: String },
    /// The server's limit of attempts came before the agent's last key.
    #[error(
        "the SSH server allows user {user} no more attempts after {tried} of the SSH agent's {held} keys"
    )]
    AgentKeysLimited {
        user: String,
        tried: usize,
        held: usize,
    },
    /// It was not reached, or hung up before it showed its host key.
    #[error("cannot connect to the SSH server {server}: {reason}")]
    Connect { server: String, reason: String },
    #[error("the SSH server did not answer in time")]
    Timeout,
    #[error("signing in to the SSH server as user {user} took too long")]
    SignInTimeout { user: String },
    #[error("SSH: {0}")]
    Protocol(#[from] russh::Error),
    #[error("the SSH server could not reach {target}: {reason}")]
    Forward { target: String, reason: String },
    #[error("cannot open the local end of the SSH tunnel: {0}")]
    Listen(#[from] std::io::Error),
}

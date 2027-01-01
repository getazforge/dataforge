//! What the commands read from and write to, besides the data sources.

use std::io;

use df_core::connection::Asked;
use forge_secrets::Secret;
use tokio::io::AsyncWrite;

pub type Password<'a> = &'a mut dyn FnMut(&Asked<'_>) -> io::Result<Secret>;

/// The process's own, or a test's.
#[expect(missing_debug_implementations, reason = "it holds closures")]
pub struct Console<'a> {
    pub input: &'a mut dyn io::Read,
    /// The answer, and nothing else.
    pub output: &'a mut (dyn AsyncWrite + Send + Unpin),
    pub remarks: &'a mut dyn io::Write,
    /// Asks for the password of a data source, or for its bastion's.
    pub password: Password<'a>,
    /// Asks for the name of the production data source it is given to be typed, and fails
    /// without a terminal.
    pub type_name: &'a mut dyn FnMut(&str) -> io::Result<String>,
}

//! What the commands read from and write to, besides the data sources.

use std::io;

use forge_secrets::Secret;
use tokio::io::AsyncWrite;

/// The process's own, or a test's.
#[expect(missing_debug_implementations, reason = "it holds closures")]
pub struct Console<'a> {
    pub input: &'a mut dyn io::Read,
    /// The answer, and nothing else.
    pub output: &'a mut (dyn AsyncWrite + Send + Unpin),
    pub remarks: &'a mut dyn io::Write,
    /// Asks for the password of the data source it is given the name of.
    pub password: &'a mut dyn FnMut(&str) -> io::Result<Secret>,
    /// Asks for the name of the production data source it is given to be typed, and fails
    /// without a terminal.
    pub type_name: &'a mut dyn FnMut(&str) -> io::Result<String>,
}

//! Dumps a PostgreSQL schema with `pg_dump` and restores it with `pg_restore` or `psql`
//! (IOX-003). The tools run as child processes; the password and the profile's TLS mode
//! reach them through their environment, never through the command line or the text shown
//! to the user. With an SSH bastion in the profile, they connect through a tunnel.

mod command;
mod run;

use std::path::PathBuf;

use forge_secrets::SecretStore;

use crate::{ConnectionProfile, CoreError};

pub use run::ToolRun;

/// What `pg_dump` writes, which also decides the tool that reads it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpFormat {
    /// A SQL script, restored with `psql`.
    Plain,
    /// The compressed archive restored with `pg_restore`.
    Custom,
}

impl DumpFormat {
    /// The restore tool, as looked up on `PATH`.
    pub fn restore_tool(self) -> &'static str {
        match self {
            Self::Plain => "psql",
            Self::Custom => "pg_restore",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DumpOptions {
    /// Path of `pg_dump`; a bare name is looked up on `PATH`.
    pub tool: PathBuf,
    pub format: DumpFormat,
    pub schema: String,
    /// The file to write.
    pub file: PathBuf,
}

impl DumpOptions {
    pub fn new(format: DumpFormat, schema: impl Into<String>, file: impl Into<PathBuf>) -> Self {
        Self {
            tool: "pg_dump".into(),
            format,
            schema: schema.into(),
            file: file.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RestoreOptions {
    /// Path of the format's restore tool; a bare name is looked up on `PATH`.
    pub tool: PathBuf,
    pub format: DumpFormat,
    /// The existing database to restore into, on the profile's server.
    pub database: String,
    /// The dump to read.
    pub file: PathBuf,
    /// All of the dump is restored, or none of it.
    pub single_transaction: bool,
}

impl RestoreOptions {
    pub fn new(format: DumpFormat, database: impl Into<String>, file: impl Into<PathBuf>) -> Self {
        Self {
            tool: format.restore_tool().into(),
            format,
            database: database.into(),
            file: file.into(),
            single_transaction: false,
        }
    }
}

/// Dumps one schema of the profile's database.
pub async fn dump(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &DumpOptions,
) -> Result<ToolRun, CoreError> {
    run::run(|config| command::dump(config, options), profile, secrets).await
}

/// Restores a dump. A read-only connection refuses it before the tool starts.
pub async fn restore(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &RestoreOptions,
) -> Result<ToolRun, CoreError> {
    if profile.config.read_only {
        let command = command::restore(&profile.config, options);
        return Err(CoreError::ReadOnly(command.shown()));
    }
    run::run(|config| command::restore(config, options), profile, secrets).await
}

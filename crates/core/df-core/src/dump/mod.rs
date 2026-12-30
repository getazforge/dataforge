//! Dumps and restores with the vendor's tools (IOX-003), chosen by the profile's engine:
//! `pg_dump` with `pg_restore` or `psql`, and `mysqldump` with `mysql`. They run as child
//! processes, and the password never reaches their command line or the text shown to the
//! user.
//!
//! The PostgreSQL tools get the password and the TLS mode through their environment, and
//! connect through a tunnel when the profile has an SSH bastion. The MySQL ones read the
//! password from a private option file, and refuse a bastion or TLS.

mod command;
mod mysql;
mod run;

use std::path::PathBuf;

use df_driver_api::{ConnectionConfig, Engine, Properties};
use forge_secrets::SecretStore;

use crate::{ConnectionProfile, CoreError, driver_properties};

pub use run::ToolRun;

/// A path no file can have, for a tool that would otherwise read one of the user's own
/// with passwords in it.
const NO_FILE: &str = if cfg!(windows) {
    "NUL"
} else {
    "/dev/null/none"
};

/// What the dump holds, which also decides the tool that reads it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpFormat {
    /// A SQL script, restored with `psql` or `mysql`. The only one MySQL has.
    Plain,
    /// The compressed archive restored with `pg_restore`.
    Custom,
}

impl DumpFormat {
    /// PostgreSQL's restore tool, as looked up on `PATH`.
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
    /// Path of `pg_dump` or `mysqldump`; a bare name is looked up on `PATH`.
    pub tool: PathBuf,
    pub format: DumpFormat,
    /// The schema to dump, which on MySQL is a database.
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

    /// A `mysqldump` of the one database in `databases`. An empty choice is refused:
    /// it never stands for every database on the server.
    pub fn mysql(databases: &[&str], file: impl Into<PathBuf>) -> Result<Self, CoreError> {
        let database = match databases {
            [database] if !database.is_empty() => *database,
            [] | [_] => return Err(CoreError::NoDatabaseChosen),
            _ => return Err(mysql::unsupported_option("dumping several databases")),
        };
        Ok(Self {
            tool: "mysqldump".into(),
            ..Self::new(DumpFormat::Plain, database, file)
        })
    }
}

#[derive(Clone, Debug)]
pub struct RestoreOptions {
    /// Path of the restore tool; a bare name is looked up on `PATH`.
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

    /// Restores a `mysqldump` script with `mysql`.
    pub fn mysql(database: impl Into<String>, file: impl Into<PathBuf>) -> Self {
        Self {
            tool: "mysql".into(),
            ..Self::new(DumpFormat::Plain, database, file)
        }
    }
}

/// The tools are given only what the engine's own driver would accept.
fn check_properties(config: &ConnectionConfig) -> Result<(), CoreError> {
    Properties::check(driver_properties(config.engine), &config.properties)?;
    Ok(())
}

/// Dumps one schema of the profile's server.
pub async fn dump(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &DumpOptions,
) -> Result<ToolRun, CoreError> {
    check_properties(&profile.config)?;
    match profile.config.engine {
        Engine::Postgres => {
            run::run(|config| command::dump(config, options), profile, secrets).await
        }
        Engine::MySql => mysql::dump(profile, secrets, options).await,
        engine => Err(CoreError::UnsupportedEngine(engine)),
    }
}

/// Restores a dump. A read-only connection refuses it before the tool starts.
pub async fn restore(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &RestoreOptions,
) -> Result<ToolRun, CoreError> {
    let config = &profile.config;
    check_properties(config)?;
    let command = match config.engine {
        Engine::Postgres => command::restore(config, options),
        Engine::MySql => mysql::restore_command(config, options, None),
        engine => return Err(CoreError::UnsupportedEngine(engine)),
    };
    if config.read_only {
        return Err(CoreError::ReadOnly(command.shown()));
    }
    match config.engine {
        Engine::MySql => mysql::restore(profile, secrets, options).await,
        _ => run::run(|config| command::restore(config, options), profile, secrets).await,
    }
}

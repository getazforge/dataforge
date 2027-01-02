//! Dumps and restores with the vendor's tools (IOX-003), chosen by the profile's engine:
//! `pg_dump` with `pg_restore` or `psql`, and `mysqldump` with `mysql`. They run as child
//! processes, and the password never reaches their command line or the text shown to the
//! user.
//!
//! The PostgreSQL tools get the password, the TLS mode and the certificates to trust through
//! their environment, and connect through a tunnel when the profile has an SSH bastion. The
//! MySQL ones read the password from a private option file, and refuse a bastion or TLS.

mod command;
pub(crate) mod file;
mod mysql;
mod private_file;
mod program;
mod run;
mod script;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, Properties};
use forge_secrets::SecretStore;

use crate::transfer::TableId;
use crate::{ConnectionProfile, CoreError, driver_properties};

pub use program::{dump_tools, find_tool, restore_tools};
pub use run::ToolRun;
pub use script::Script;

/// Takes each line a tool writes, while it runs.
pub type Messages<'a> = &'a mut (dyn FnMut(&str) + Send);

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
    /// The format of the dump in `file`, told by its first bytes.
    pub fn of_file(file: &Path) -> std::io::Result<Self> {
        let mut start = Vec::new();
        let magic = b"PGDMP";
        File::open(file)?
            .take(magic.len() as u64)
            .read_to_end(&mut start)?;
        Ok(if start == magic {
            Self::Custom
        } else {
            Self::Plain
        })
    }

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpOptions {
    /// Path of `pg_dump` or `mysqldump`; a bare name is looked up on `PATH`.
    pub tool: PathBuf,
    pub format: DumpFormat,
    /// The schemas to dump, which on MySQL are databases. On PostgreSQL none stands for
    /// the whole database; MySQL refuses it.
    pub schemas: Vec<String>,
    /// Only these tables; none stands for everything in the schemas. On MySQL they are
    /// all of the one database chosen.
    pub tables: Vec<TableId>,
    /// The file to write.
    pub file: PathBuf,
    /// The script drops each object, if it exists, before it creates it. PostgreSQL's
    /// plain format only, and not with `data_only`.
    pub drop_first: bool,
    /// The script creates the database and connects to it. PostgreSQL's plain format only.
    pub create_database: bool,
    /// The rows without the objects that hold them. PostgreSQL only.
    pub data_only: bool,
}

impl DumpOptions {
    pub fn new(format: DumpFormat, schema: impl Into<String>, file: impl Into<PathBuf>) -> Self {
        Self {
            tool: "pg_dump".into(),
            format,
            schemas: vec![schema.into()],
            tables: Vec::new(),
            file: file.into(),
            drop_first: false,
            create_database: false,
            data_only: false,
        }
    }

    /// A `mysqldump` of `databases`. An empty choice is refused: it never stands for every
    /// database on the server.
    pub fn mysql(databases: &[&str], file: impl Into<PathBuf>) -> Result<Self, CoreError> {
        let options = Self {
            tool: "mysqldump".into(),
            schemas: databases.iter().map(|&name| name.to_owned()).collect(),
            ..Self::new(DumpFormat::Plain, "", file)
        };
        mysql::check_choice(&options)?;
        Ok(options)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreOptions {
    /// Path of the restore tool; a bare name is looked up on `PATH`.
    pub tool: PathBuf,
    pub format: DumpFormat,
    /// The existing database to restore into, on the profile's server.
    pub database: String,
    /// The dump to read.
    pub file: PathBuf,
    /// Drops each object of the dump, if it exists, before it creates it. Only for
    /// PostgreSQL's custom format: a script has its own `drop` statements or none.
    pub drop_first: bool,
    /// All of the dump is restored, or none of it. PostgreSQL only.
    pub single_transaction: bool,
    /// What [`read_script`] found, once the user was told: only that file is restored.
    /// Without it [`restore`] reads the script itself.
    pub script: Option<Script>,
}

impl RestoreOptions {
    pub fn new(format: DumpFormat, database: impl Into<String>, file: impl Into<PathBuf>) -> Self {
        Self {
            tool: format.restore_tool().into(),
            format,
            database: database.into(),
            file: file.into(),
            drop_first: false,
            single_transaction: false,
            script: None,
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

/// The tools need a server, and are given only what the engine's own driver would accept.
fn check_server(profile: &ConnectionProfile) -> Result<(), CoreError> {
    if profile.ddl.is_some() {
        let message = "a data source made from SQL files has no server to dump or restore";
        let error = DriverError::new(ErrorKind::Unsupported, message);
        return Err(error.into());
    }
    let config = &profile.config;
    Properties::check(driver_properties(config.engine), &config.properties)?;
    Ok(())
}

/// The command line [`dump`] runs for `options`, without the password, or why it refuses
/// them. It names the profile's own address, also when a tunnel leads to it, the chosen
/// file, though the tool is handed a new one that then replaces it, and not the option
/// file the MySQL tools are handed.
pub fn command_line(
    profile: &ConnectionProfile,
    options: &DumpOptions,
) -> Result<String, CoreError> {
    let config = &profile.config;
    check_server(profile)?;
    let command = match config.engine {
        Engine::Postgres => {
            run::check(profile)?;
            command::dump(config, options)
        }
        Engine::MySql | Engine::MariaDb => {
            mysql::check_dump(profile, options)?;
            mysql::dump_command(config, options, None)
        }
        engine => return Err(CoreError::UnsupportedEngine(engine)),
    };
    Ok(command.shown())
}

/// Dumps what `options` choose of the profile's server, handing `messages` what the tool
/// says. Dropping the future ends the tool. The chosen file is written, or replaced, only
/// by a dump that ends well; [`ToolRun::command_line`] names the file the tool wrote.
pub async fn dump(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &DumpOptions,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    // Refuses here what it would refuse there.
    command_line(profile, options)?;
    // Dropped after the tool, which is then no longer writing.
    let output = file::Output::create(&options.file)?;
    if let Some(new) = output.new_file() {
        messages(&format!(
            "writing to {}, which replaces {} if the dump ends well",
            new.display(),
            options.file.display()
        ));
    }
    let options = &DumpOptions {
        file: output.path().to_owned(),
        ..options.clone()
    };
    let run = match profile.config.engine {
        Engine::Postgres => {
            let command = |config: &ConnectionConfig| Ok(command::dump(config, options));
            run::run(command, profile, secrets, messages).await
        }
        Engine::MySql | Engine::MariaDb => mysql::dump(profile, secrets, options, messages).await,
        engine => Err(CoreError::UnsupportedEngine(engine)),
    }?;
    output.keep().await?;
    Ok(run)
}

/// The command line [`restore`] runs for `options`, as [`command_line`] shows a dump's, or
/// why it refuses them. What a script holds is only read by [`restore`].
pub fn restore_command_line(
    profile: &ConnectionProfile,
    options: &RestoreOptions,
) -> Result<String, CoreError> {
    let config = &profile.config;
    check_server(profile)?;
    let command = match config.engine {
        Engine::Postgres => {
            run::check(profile)?;
            command::check_restore(options)?;
            command::restore(config, options)
        }
        Engine::MySql | Engine::MariaDb => {
            mysql::check_restore(profile, options)?;
            mysql::restore_command(config, options, None)
        }
        engine => return Err(CoreError::UnsupportedEngine(engine)),
    };
    if config.read_only {
        return Err(CoreError::ReadOnly(command.shown()));
    }
    Ok(command.shown())
}

/// Reads the script `options` restore into an `engine`, to tell where it goes before
/// [`restore`] runs it, or why it is refused. `None` when what restores it takes no script.
pub async fn read_script(
    engine: Engine,
    options: &RestoreOptions,
) -> Result<Option<Script>, CoreError> {
    match (engine, options.format) {
        (Engine::Postgres, DumpFormat::Plain) => script::read(&options.file).await.map(Some),
        (Engine::MySql | Engine::MariaDb, DumpFormat::Plain) => {
            mysql::read_script(&options.file).await.map(Some)
        }
        _ => Ok(None),
    }
}

/// Restores a dump, handing `messages` what the tool says. Dropping the future ends the
/// tool. A read-only connection refuses it before the tool starts, and so does a script
/// that would make `psql` run programs or use files, one that cannot be read, or one that
/// changed since it was read.
pub async fn restore(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &RestoreOptions,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    // Refuses here what it would refuse there.
    restore_command_line(profile, options)?;
    let engine = profile.config.engine;
    let script = match &options.script {
        Some(script) => Some(script.clone()),
        None => read_script(engine, options).await?,
    };
    // Right before the tool starts.
    let check_unchanged = || match &script {
        Some(script) => script.check_unchanged(&options.file),
        None => Ok(()),
    };
    match engine {
        Engine::Postgres => {
            let command = |config: &ConnectionConfig| {
                check_unchanged()?;
                Ok(command::restore(config, options))
            };
            run::run(command, profile, secrets, messages).await
        }
        Engine::MySql | Engine::MariaDb => {
            mysql::restore(profile, secrets, options, check_unchanged, messages).await
        }
        engine => Err(CoreError::UnsupportedEngine(engine)),
    }
}

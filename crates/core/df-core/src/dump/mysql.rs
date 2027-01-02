//! `mysqldump` and `mysql`: their command lines, and the private option file that hands
//! them the password.

mod script;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, Property, SslMode};
use forge_secrets::SecretStore;
use tokio::process::Command;

use super::command::ToolCommand;
use super::program::is_mariadb;
use super::run::{ToolRun, finish};
use super::{DumpFormat, DumpOptions, Messages, NO_FILE, RestoreOptions};
use crate::connection::password;
use crate::{ConnectionProfile, CoreError};

pub(super) use script::read_script;

pub(super) async fn dump(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &DumpOptions,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    let file = option_file(profile, secrets)?;
    let command = dump_command(&profile.config, options, Some(&file.path));
    run(command, messages).await
}

/// Refuses what the tool would not honour, before it starts.
pub(super) fn check_dump(
    profile: &ConnectionProfile,
    options: &DumpOptions,
) -> Result<(), CoreError> {
    if options.format != DumpFormat::Plain {
        return Err(unsupported_option("the custom dump format"));
    }
    let postgres_only = [
        (options.drop_first, "dropping objects first"),
        (options.create_database, "creating the database"),
        (options.data_only, "dumping only the data"),
    ];
    if let Some((_, option)) = postgres_only.into_iter().find(|(asked, _)| *asked) {
        return Err(unsupported_option(option));
    }
    check_choice(options)?;
    check_connection(profile)
}

pub(super) fn check_choice(options: &DumpOptions) -> Result<(), CoreError> {
    let databases = &options.schemas;
    if databases.is_empty() || databases.iter().any(String::is_empty) {
        return Err(CoreError::NoDatabaseChosen);
    }
    let mut tables = options.tables.iter();
    if databases.len() > 1 && !options.tables.is_empty()
        || tables.any(|table| table.schema != databases[0])
    {
        return Err(unsupported_option("choosing tables of several databases"));
    }
    Ok(())
}

/// Refuses what the tool would not honour, before it starts.
pub(super) fn check_restore(
    profile: &ConnectionProfile,
    options: &RestoreOptions,
) -> Result<(), CoreError> {
    if options.format != DumpFormat::Plain {
        return Err(unsupported_option("the custom dump format"));
    }
    // MySQL commits every `create` and `drop` on its own.
    if options.single_transaction {
        return Err(unsupported_option("restoring in one transaction"));
    }
    if options.drop_first {
        return Err(unsupported_option("dropping objects first"));
    }
    check_connection(profile)
}

pub(super) async fn restore(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
    options: &RestoreOptions,
    check_unchanged: impl FnOnce() -> Result<(), CoreError>,
    messages: Messages<'_>,
) -> Result<ToolRun, CoreError> {
    let file = option_file(profile, secrets)?;
    let command = restore_command(&profile.config, options, Some(&file.path));
    check_unchanged()?;
    run(command, messages).await
}

fn unsupported_option(option: &'static str) -> CoreError {
    CoreError::UnsupportedOption {
        engine: Engine::MySql,
        option,
    }
}

/// Refuses a connection the tools could not make as the driver does.
fn check_connection(profile: &ConnectionProfile) -> Result<(), CoreError> {
    let refusal = if profile.ssh.is_some() {
        Some("the MySQL tools cannot go through an SSH tunnel yet")
    } else if profile.config.ssl_mode != SslMode::Disable {
        Some("the MySQL tools do not support TLS yet")
    } else {
        None
    };
    if let Some(message) = refusal {
        let error = DriverError::new(ErrorKind::Unsupported, message);
        return Err(CoreError::Driver(error));
    }
    Ok(())
}

fn option_file(
    profile: &ConnectionProfile,
    secrets: &dyn SecretStore,
) -> Result<OptionFile, CoreError> {
    let password = password(profile, secrets)?;
    Ok(OptionFile::create(password.as_deref().map(String::as_str))?)
}

async fn run(command: ToolCommand, messages: Messages<'_>) -> Result<ToolRun, CoreError> {
    let child = child(&command)?;
    let run = finish(&command, child, messages).await?;
    if run.exit_code == Some(0) {
        Ok(run)
    } else {
        Err(CoreError::ToolFailed(Box::new(run)))
    }
}

fn child(command: &ToolCommand) -> Result<Command, CoreError> {
    let input = match &command.input {
        Some(path) => Stdio::from(File::open(path).map_err(|err| {
            std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))
        })?),
        None => Stdio::null(),
    };
    let mut child = Command::new(&command.program);
    child
        .args(&command.args)
        .stdin(input)
        .kill_on_drop(true)
        // An inherited password would be used when the profile has none.
        .env_remove("MYSQL_PWD")
        // `.mylogin.cnf` is read even with `--defaults-file`, and wins over it: this
        // names a login file that does not exist.
        .env("MYSQL_TEST_LOGIN_FILE", NO_FILE);
    Ok(child)
}

/// The options every tool takes. `option_file` is `None` only for a command that is
/// shown and never run.
fn command(program: &Path, config: &ConnectionConfig, option_file: Option<&Path>) -> ToolCommand {
    let mut command = ToolCommand::bare(program);
    // Must come first. It replaces the machine's and the user's option files, which
    // could override the password or add options nobody chose, `all-databases` among
    // them.
    if let Some(path) = option_file {
        command.path_arg("--defaults-file=", path);
    }
    let host = config
        .host_addr
        .map_or_else(|| config.host.clone(), |address| address.to_string());
    command.arg(format!("--host={host}"));
    command.arg(format!("--port={}", config.port));
    // Otherwise `localhost` means the local socket, and the port is ignored.
    command.arg("--protocol=tcp");
    if let Some(user) = &config.user {
        command.arg(format!("--user={user}"));
    }
    // The tools' own default is to use TLS when the server offers it.
    if is_mariadb(program) {
        command.arg("--skip-ssl");
    } else {
        command.arg("--ssl-mode=DISABLED");
        // Without TLS, `caching_sha2_password` needs the server's key to send the password,
        // which the driver asks for too.
        command.arg("--get-server-public-key");
    }
    command
}

pub(super) fn dump_command(
    config: &ConnectionConfig,
    options: &DumpOptions,
    option_file: Option<&Path>,
) -> ToolCommand {
    let mut command = command(&options.tool, config, option_file);
    // It says nothing of its progress otherwise.
    command.arg("--verbose");
    // One consistent snapshot of the InnoDB tables, without locking out writers.
    command.arg("--single-transaction");
    command.arg("--triggers");
    // Stored programs are part of the database, not of its tables, and are left out by
    // default.
    if options.tables.is_empty() {
        command.arg("--routines");
        command.arg("--events");
    }
    // Binary values as hexadecimal, which no character set conversion can damage.
    command.arg("--hex-blob");
    // Without these the dump needs server-wide privileges, to read tablespaces and to
    // restore the source's replication position.
    command.arg("--no-tablespaces");
    if !is_mariadb(&options.tool) {
        command.arg("--set-gtid-purged=OFF");
        // MySQL's tool asks for statistics MariaDB does not have.
        if config.engine == Engine::MariaDb {
            command.arg("--column-statistics=0");
        }
    }
    command.path_arg("--result-file=", &options.file);
    // `mysqldump` has an option for none of them.
    command.properties(&config.properties, &[]);
    // A database named without `--databases` is dumped with no `create database` or
    // `use`, so it restores into whichever database is chosen then. Several need both.
    if options.schemas.len() > 1 {
        command.arg("--databases");
    }
    // After `--`, a name starting with a dash is still a name.
    command.arg("--");
    for database in &options.schemas {
        command.arg(database);
    }
    for table in &options.tables {
        command.arg(&table.table);
    }
    command
}

pub(super) fn restore_command(
    config: &ConnectionConfig,
    options: &RestoreOptions,
    option_file: Option<&Path>,
) -> ToolCommand {
    let mut command = command(&options.tool, config, option_file);
    // Takes the bytes of the script as they are, and turns off the client's own
    // commands, `\!` among them, which a dump file could use to run a shell.
    command.arg("--binary-mode");
    // Nor can `load data local` send a file of this machine to the server.
    command.arg("--local-infile=0");
    // Routines and views keep their comments.
    command.arg("--comments");
    command.arg(format!("--database={}", options.database));
    let timeout = (Property::CONNECT_TIMEOUT.name, "--connect-timeout=");
    command.properties(&config.properties, &[timeout]);
    command.input = Some(options.file.clone());
    command
}

/// A file only its owner can read, holding the password; removed when dropped, so when
/// the run ends, fails or is abandoned.
struct OptionFile {
    path: PathBuf,
}

impl OptionFile {
    fn create(password: Option<&str>) -> std::io::Result<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "dataforge-mysql-{}-{}-{nanos}.cnf",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        // Never follows or reuses a file someone else put there.
        let mut file = forge_files::create_file(&path)?;
        let guard = Self { path };
        file.write_all(contents(password).as_bytes())?;
        Ok(guard)
    }
}

impl Drop for OptionFile {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_file(&self.path) {
            tracing::warn!(path = %self.path.display(), %err, "could not remove an option file");
        }
    }
}

fn contents(password: Option<&str>) -> String {
    let Some(password) = password else {
        return "[client]\n".to_owned();
    };
    let mut quoted = String::new();
    for c in password.chars() {
        match c {
            '\\' => quoted.push_str(r"\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str(r"\n"),
            '\r' => quoted.push_str(r"\r"),
            _ => quoted.push(c),
        }
    }
    format!("[client]\npassword=\"{quoted}\"\n")
}

#[cfg(test)]
mod tests;

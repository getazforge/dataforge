//! The command line of each tool. No argument ever holds the password.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use df_driver_api::ConnectionConfig;
use df_sql::quote;

use super::{DumpFormat, DumpOptions, RestoreOptions};

#[derive(Debug)]
pub(super) struct ToolCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The file the tool reads as its standard input.
    pub input: Option<PathBuf>,
}

impl ToolCommand {
    pub(super) fn bare(program: &Path) -> Self {
        Self {
            program: program.to_owned(),
            args: Vec::new(),
            input: None,
        }
    }

    /// The host, port and user every tool takes. `--no-password` makes a missing or
    /// wrong password an error instead of a prompt nobody can answer.
    fn new(program: &Path, config: &ConnectionConfig) -> Self {
        let mut command = Self::bare(program);
        command.arg(format!("--host={}", config.host));
        command.arg(format!("--port={}", config.port));
        if let Some(user) = &config.user {
            command.arg(format!("--username={user}"));
        }
        command.arg("--no-password");
        command
    }

    pub(super) fn arg(&mut self, arg: impl Into<OsString>) {
        self.args.push(arg.into());
    }

    pub(super) fn path_arg(&mut self, option: &str, path: &Path) {
        let mut arg = OsString::from(option);
        arg.push(path);
        self.args.push(arg);
    }

    /// The command line as the user reads it, quoted as a shell would need.
    pub fn shown(&self) -> String {
        let word = |word: &OsStr| shell_word(&word.to_string_lossy());
        let mut shown: Vec<String> = std::iter::once(self.program.as_os_str())
            .chain(self.args.iter().map(OsString::as_os_str))
            .map(word)
            .collect();
        if let Some(input) = &self.input {
            shown.push("<".to_owned());
            shown.push(word(input.as_os_str()));
        }
        shown.join(" ")
    }
}

pub(super) fn dump(config: &ConnectionConfig, options: &DumpOptions) -> ToolCommand {
    let mut command = ToolCommand::new(&options.tool, config);
    command.arg(format!("--format={}", options.format.name()));
    // `--schema` takes a pattern: quoting makes it match this name only.
    command.arg(format!("--schema={}", quote::ident(&options.schema)));
    command.path_arg("--file=", &options.file);
    command.arg(database_arg(&config.database));
    command
}

pub(super) fn restore(config: &ConnectionConfig, options: &RestoreOptions) -> ToolCommand {
    let mut command = ToolCommand::new(&options.tool, config);
    match options.format {
        DumpFormat::Plain => {
            command.arg("--no-psqlrc");
            // Without it psql carries on after an error and still exits with 0.
            command.arg("--set=ON_ERROR_STOP=1");
        }
        DumpFormat::Custom => command.arg("--exit-on-error"),
    }
    if options.single_transaction {
        command.arg("--single-transaction");
    }
    command.arg(database_arg(&options.database));
    match options.format {
        DumpFormat::Plain => command.path_arg("--file=", &options.file),
        DumpFormat::Custom => command.arg(options.file.as_os_str()),
    }
    command
}

/// libpq reads a database name holding `=` or a URI prefix as a connection string,
/// which could send the password to another server: such a name is passed quoted
/// inside a connection string of its own.
fn database_arg(database: &str) -> String {
    let is_connection_string = database.contains('=')
        || database.starts_with("postgresql://")
        || database.starts_with("postgres://");
    if is_connection_string {
        let escaped = database.replace('\\', "\\\\").replace('\'', "\\'");
        format!("--dbname=dbname='{escaped}'")
    } else {
        format!("--dbname={database}")
    }
}

fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || "-_=./:,@+".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{Engine, SslMode};

    use super::*;

    fn config() -> ConnectionConfig {
        ConnectionConfig {
            name: "shop".to_owned(),
            engine: Engine::Postgres,
            host: "db.example".to_owned(),
            host_addr: None,
            port: 5433,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
        }
    }

    const CONNECTION: &str = "--host=db.example --port=5433 --username=audit --no-password";

    #[test]
    fn dump_command_lines() {
        let cases = [
            (
                DumpFormat::Plain,
                "catalog",
                "--format=plain --schema=catalog",
            ),
            (
                DumpFormat::Custom,
                "catalog",
                "--format=custom --schema=catalog",
            ),
            (
                DumpFormat::Custom,
                "My.*",
                r#"--format=custom '--schema="My.*"'"#,
            ),
        ];
        for (format, schema, options) in cases {
            let command = dump(&config(), &DumpOptions::new(format, schema, "out.dump"));
            assert_eq!(
                command.shown(),
                format!("pg_dump {CONNECTION} {options} --file=out.dump --dbname=shop")
            );
        }
    }

    #[test]
    fn restore_command_lines() {
        let cases = [
            (
                DumpFormat::Plain,
                false,
                "psql",
                "--no-psqlrc --set=ON_ERROR_STOP=1 --dbname=copy --file=in.sql",
            ),
            (
                DumpFormat::Plain,
                true,
                "psql",
                "--no-psqlrc --set=ON_ERROR_STOP=1 --single-transaction --dbname=copy --file=in.sql",
            ),
            (
                DumpFormat::Custom,
                false,
                "pg_restore",
                "--exit-on-error --dbname=copy in.sql",
            ),
            (
                DumpFormat::Custom,
                true,
                "pg_restore",
                "--exit-on-error --single-transaction --dbname=copy in.sql",
            ),
        ];
        for (format, single_transaction, tool, rest) in cases {
            let mut options = RestoreOptions::new(format, "copy", "in.sql");
            options.single_transaction = single_transaction;
            assert_eq!(
                restore(&config(), &options).shown(),
                format!("{tool} {CONNECTION} {rest}")
            );
        }
    }

    #[test]
    fn a_database_name_is_never_read_as_a_connection_string() {
        let cases = [
            ("shop", "--dbname=shop"),
            ("host=evil", "--dbname=dbname='host=evil'"),
            (r"a='b\", r"--dbname=dbname='a=\'b\\'"),
            ("postgres://evil/db", "--dbname=dbname='postgres://evil/db'"),
        ];
        for (database, expected) in cases {
            assert_eq!(database_arg(database), expected);
        }
    }

    #[test]
    fn shown_words_are_quoted_as_a_shell_needs() {
        let cases = [
            ("--file=a.sql", "--file=a.sql"),
            ("--file=my dumps/a.sql", "'--file=my dumps/a.sql'"),
            ("it's", r"'it'\''s'"),
            ("", "''"),
        ];
        for (word, expected) in cases {
            assert_eq!(shell_word(word), expected);
        }
    }
}

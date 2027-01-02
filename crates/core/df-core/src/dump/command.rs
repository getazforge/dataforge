//! The command line of each tool. No argument ever holds the password.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use df_driver_api::{ConnectionConfig, Engine};
use df_driver_postgres::{CLIENT_PROPERTIES, startup_options};
use df_sql::quote;

use super::{DumpFormat, DumpOptions, RestoreOptions};
use crate::CoreError;
use crate::transfer::TableId;

/// The settings `pg_dump` and `pg_restore` set again once connected, whatever the session
/// started with (checked in the sources of 17 and 18). `psql` sets none of its own.
const SET_BY_THE_TOOL: [&str; 3] = ["statement_timeout", "lock_timeout", "search_path"];

#[derive(Debug)]
pub(super) struct ToolCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The file the tool reads as its standard input.
    pub input: Option<PathBuf>,
    /// The names of the connection's properties the tool has no way to take.
    pub left_out: Vec<String>,
    /// The names of the connection's properties the tool replaces with its own settings.
    pub overridden: Vec<String>,
}

impl ToolCommand {
    pub(super) fn bare(program: &Path) -> Self {
        Self {
            program: program.to_owned(),
            args: Vec::new(),
            input: None,
            left_out: Vec::new(),
            overridden: Vec::new(),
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

    /// Adds an argument for each of the `given` properties that `options` has one for, and
    /// leaves the others out.
    pub(super) fn properties(&mut self, given: &[(String, String)], options: &[(&str, &str)]) {
        for (name, value) in given {
            match options.iter().find(|(property, _)| property == name) {
                Some((_, option)) => self.arg(format!("{option}{value}")),
                None => self.left_out.push(name.clone()),
            }
        }
    }

    /// Notes which of the `given` properties `pg_dump` and `pg_restore` will replace.
    fn note_overridden(&mut self, given: &[(String, String)]) {
        let names = given.iter().map(|(name, _)| name);
        let replaced = names.filter(|name| SET_BY_THE_TOOL.contains(&name.as_str()));
        self.overridden = replaced.cloned().collect();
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
    // It says nothing of its progress otherwise.
    command.arg("--verbose");
    command.arg(format!("--format={}", options.format.name()));
    if options.drop_first {
        command.arg("--clean");
        command.arg("--if-exists");
    }
    if options.create_database {
        command.arg("--create");
    }
    if options.data_only {
        command.arg("--data-only");
    }
    // Both take a pattern: quoting makes it match this name only. With a table chosen the
    // tool ignores the schemas, so they are not given.
    for TableId { schema, table } in &options.tables {
        command.arg(format!("--table={}", quote::qualified(schema, table)));
    }
    if options.tables.is_empty() {
        for schema in &options.schemas {
            command.arg(format!("--schema={}", quote::ident(schema)));
        }
    }
    command.path_arg("--file=", &options.file);
    command.arg(database_arg(&config.database, &config.properties));
    command.note_overridden(&config.properties);
    command
}

/// Refuses what `psql` has no option for.
pub(super) fn check_restore(options: &RestoreOptions) -> Result<(), CoreError> {
    if options.drop_first && options.format == DumpFormat::Plain {
        return Err(CoreError::UnsupportedOption {
            engine: Engine::Postgres,
            option: "dropping first what a script creates",
        });
    }
    Ok(())
}

pub(super) fn restore(config: &ConnectionConfig, options: &RestoreOptions) -> ToolCommand {
    let mut command = ToolCommand::new(&options.tool, config);
    match options.format {
        DumpFormat::Plain => {
            command.arg("--no-psqlrc");
            // Without it psql carries on after an error and still exits with 0.
            command.arg("--set=ON_ERROR_STOP=1");
        }
        DumpFormat::Custom => {
            // It says nothing of its progress otherwise.
            command.arg("--verbose");
            command.arg("--exit-on-error");
        }
    }
    if options.drop_first {
        command.arg("--clean");
        command.arg("--if-exists");
    }
    if options.single_transaction {
        command.arg("--single-transaction");
    }
    command.arg(database_arg(&options.database, &config.properties));
    match options.format {
        DumpFormat::Plain => command.path_arg("--file=", &options.file),
        DumpFormat::Custom => {
            command.arg(options.file.as_os_str());
            command.note_overridden(&config.properties);
        }
    }
    command
}

/// The database, with the connection's `properties` as libpq takes them: in a connection
/// string, the client's under their own names and the server's in `options`.
///
/// libpq also reads a database name holding `=` or a URI prefix as a connection string,
/// which could send the password to another server: such a name is passed quoted
/// inside a connection string of its own.
fn database_arg(database: &str, properties: &[(String, String)]) -> String {
    let is_connection_string = database.contains('=')
        || database.starts_with("postgresql://")
        || database.starts_with("postgres://");
    if !is_connection_string && properties.is_empty() {
        return format!("--dbname={database}");
    }
    let mut arg = format!("--dbname=dbname={}", quoted(database));
    for (name, value) in properties {
        // Numbers, which need no quotes.
        if CLIENT_PROPERTIES.contains(&name.as_str()) {
            arg.push_str(&format!(" {name}={value}"));
        }
    }
    let options = startup_options(properties);
    if !options.is_empty() {
        arg.push_str(&format!(" options={}", quoted(&options)));
    }
    arg
}

/// `value` as a connection string takes it.
fn quoted(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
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
    use df_driver_api::SslMode;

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
            trusted_certificate: None,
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
                format!("pg_dump {CONNECTION} --verbose {options} --file=out.dump --dbname=shop")
            );
        }
    }

    #[test]
    fn each_dump_option_is_an_argument() {
        let table = |schema: &str, table: &str| TableId {
            schema: schema.to_owned(),
            table: table.to_owned(),
        };
        let base = || DumpOptions::new(DumpFormat::Plain, "a", "o");
        let cases = [
            (
                DumpOptions {
                    schemas: vec!["a".to_owned(), "b c".to_owned()],
                    ..base()
                },
                r#"--schema=a '--schema="b c"'"#,
            ),
            (
                DumpOptions {
                    tables: vec![table("a", "t"), table("a", "t*")],
                    ..base()
                },
                r#"--table=a.t '--table=a."t*"'"#,
            ),
            (
                DumpOptions {
                    schemas: Vec::new(),
                    drop_first: true,
                    create_database: true,
                    ..base()
                },
                "--clean --if-exists --create",
            ),
            (
                DumpOptions {
                    data_only: true,
                    ..base()
                },
                "--data-only --schema=a",
            ),
        ];
        for (options, expected) in cases {
            assert_eq!(
                dump(&config(), &options).shown(),
                format!(
                    "pg_dump {CONNECTION} --verbose --format=plain {expected} --file=o --dbname=shop"
                )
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
                "--verbose --exit-on-error --dbname=copy in.sql",
            ),
            (
                DumpFormat::Custom,
                true,
                "pg_restore",
                "--verbose --exit-on-error --single-transaction --dbname=copy in.sql",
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
    fn only_an_archive_is_told_to_drop_first() {
        let mut options = RestoreOptions::new(DumpFormat::Custom, "copy", "in.dump");
        options.drop_first = true;
        assert!(check_restore(&options).is_ok());
        let shown = restore(&config(), &options).shown();
        assert!(shown.contains(" --clean --if-exists "), "{shown}");
        options.format = DumpFormat::Plain;
        let refused = check_restore(&options);
        assert!(matches!(refused, Err(CoreError::UnsupportedOption { .. })));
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
            assert_eq!(database_arg(database, &[]), expected);
        }
    }

    fn properties(given: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        given.iter().map(owned).collect()
    }

    #[test]
    fn properties_go_in_the_connection_string() {
        let cases = [
            (
                &[("connect_timeout", "3"), ("keepalives_idle", "60")][..],
                "--dbname=dbname='shop' connect_timeout=3 keepalives_idle=60",
            ),
            (
                &[("statement_timeout", "500"), ("timezone", "UTC")],
                "--dbname=dbname='shop' options='-c statement_timeout=500 -c timezone=UTC'",
            ),
            (
                &[("search_path", r"it's, a\b ")],
                r"--dbname=dbname='shop' options='-c search_path=it\'s,\\ a\\\\b\\ '",
            ),
        ];
        for (given, expected) in cases {
            assert_eq!(database_arg("shop", &properties(given)), expected);
        }
    }

    #[test]
    fn every_postgres_command_takes_the_properties() {
        let config = ConnectionConfig {
            properties: properties(&[("connect_timeout", "3"), ("lock_timeout", "500")]),
            ..config()
        };
        let plain = RestoreOptions::new(DumpFormat::Plain, "copy", "in.sql");
        let custom = RestoreOptions::new(DumpFormat::Custom, "copy", "in.dump");
        let commands = [
            (
                dump(&config, &DumpOptions::new(DumpFormat::Plain, "s", "o")),
                "shop",
                &["lock_timeout"][..],
            ),
            (restore(&config, &plain), "copy", &[]),
            (restore(&config, &custom), "copy", &["lock_timeout"]),
        ];
        for (command, database, overridden) in commands {
            let expected = format!(
                "--dbname=dbname='{database}' connect_timeout=3 options='-c lock_timeout=500'"
            );
            assert!(command.args.iter().any(|arg| *arg == *expected));
            assert!(command.left_out.is_empty());
            assert_eq!(command.overridden, overridden);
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

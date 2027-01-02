//! What the command line asks for. An argument that is refused is never repeated whole:
//! it may be a password.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context, bail, ensure};
use df_core::connection::{BundledDriver, bundled_drivers};
use df_driver_api::{Engine, SslMode};

use crate::results::Style;

pub const USAGE: &str = "\
Usage:
  dataforge-cli sources list [--json]
  dataforge-cli sources add <name> --engine <engine> [--host <host>] [--port <port>]
                [--database <database>] [--user <user>] [--ssl-mode <mode>]
                [--root-cert <file>] [--no-password] [--json]
  dataforge-cli sources test <name> [--json]
  dataforge-cli query <source> (<sql> | --file <path> | -) [--csv | --json] [--write]
  dataforge-cli export <source> (--table <schema.table> | --query <sql> | --file <path>)
                --to <path> [--format <format>] [--overwrite] [--json]

Engines: postgres, mysql, mariadb, sqlite, sqlserver, mongodb, redis
SSL modes: disable, require, verify-ca, verify-full
Formats: csv, json, xlsx, sql-insert, markdown; the extension of the file by default
The database of SQLite is its file.
A query with `-` is read from standard input. Without --write it can only read.";

/// The options that take a value.
const VALUES: [&str; 12] = [
    "engine",
    "host",
    "port",
    "database",
    "user",
    "ssl-mode",
    "file",
    "table",
    "query",
    "to",
    "format",
    "root-cert",
];
/// The options that take none.
const FLAGS: [&str; 5] = ["json", "csv", "write", "no-password", "overwrite"];

pub struct Arguments {
    pub command: Command,
    pub json: bool,
}

pub enum Command {
    Help,
    List,
    Add(NewSource),
    Test { name: String },
    Query(Query),
    Export(Export),
}

pub struct Export {
    pub source: String,
    pub rows: Rows,
    pub to: PathBuf,
    /// `None` is the one of the file's extension.
    pub format: Option<String>,
    pub overwrite: bool,
}

/// What an export writes.
pub enum Rows {
    Table { schema: String, name: String },
    Query(Script),
}

pub struct Query {
    pub source: String,
    pub script: Script,
    pub style: Style,
    pub write: bool,
}

/// Where the statements of a query are.
pub enum Script {
    Text(String),
    File(String),
    Input,
}

/// `None` leaves what a new data source of the engine has.
pub struct NewSource {
    pub name: String,
    pub driver: BundledDriver,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    pub user: Option<String>,
    pub ssl_mode: Option<SslMode>,
    /// The CA file of a mode that checks the certificate.
    pub root_cert: Option<String>,
    pub no_password: bool,
}

/// An engine as `--engine` takes it.
pub fn engine_name(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => "postgres",
        Engine::MySql => "mysql",
        Engine::MariaDb => "mariadb",
        Engine::Sqlite => "sqlite",
        Engine::SqlServer => "sqlserver",
        Engine::MongoDb => "mongodb",
        Engine::Redis => "redis",
    }
}

pub fn parse(arguments: Vec<String>) -> anyhow::Result<Arguments> {
    let mut words = Vec::new();
    let mut values = BTreeMap::new();
    let mut flags = BTreeSet::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let Some(option) = argument.strip_prefix("--") else {
            if argument == "-h" {
                return Ok(help());
            }
            words.push(argument);
            continue;
        };
        let (name, value) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (option, None),
        };
        match name {
            "help" if value.is_none() => return Ok(help()),
            _ => {
                if value.is_none()
                    && let Some(flag) = FLAGS.into_iter().find(|flag| *flag == name)
                {
                    flags.insert(flag);
                    continue;
                }
                let known = VALUES.into_iter().find(|known| *known == name);
                let known = known.with_context(|| format!("unknown option --{name}\n{USAGE}"))?;
                let value = value
                    .or_else(|| arguments.next().filter(|next| !next.starts_with("--")))
                    .with_context(|| format!("--{known} needs a value"))?;
                ensure!(
                    values.insert(known, value).is_none(),
                    "--{known} is given twice"
                );
            }
        }
    }

    let json = flags.remove("json");
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match words[..] {
        ["sources", "add", name] => {
            let no_password = flags.remove("no-password");
            Command::Add(new_source(name, &mut values, no_password)?)
        }
        ["sources", "list"] => Command::List,
        ["sources", "test", name] => Command::Test {
            name: name.to_owned(),
        },
        ["query", source, ref script @ ..] => {
            let script = match (script, values.remove("file")) {
                ([], Some(path)) => Script::File(path),
                (["-"], None) => Script::Input,
                ([sql], None) => Script::Text((*sql).to_owned()),
                _ => bail!("give the query once: as text, with --file or with -\n{USAGE}"),
            };
            let style = match (json, flags.remove("csv")) {
                (true, true) => bail!("--csv and --json exclude each other"),
                (true, false) => Style::Json,
                (false, true) => Style::Csv,
                (false, false) => Style::Table,
            };
            Command::Query(Query {
                source: source.to_owned(),
                script,
                style,
                write: flags.remove("write"),
            })
        }
        ["export", source] => {
            let overwrite = flags.remove("overwrite");
            Command::Export(export(source, &mut values, overwrite)?)
        }
        _ => bail!("{USAGE}"),
    };
    if let Some(left) = values.keys().chain(&flags).next() {
        bail!("this command does not take --{left}");
    }
    Ok(Arguments { command, json })
}

fn help() -> Arguments {
    Arguments {
        command: Command::Help,
        json: false,
    }
}

fn export(
    source: &str,
    values: &mut BTreeMap<&str, String>,
    overwrite: bool,
) -> anyhow::Result<Export> {
    let given = ["table", "query", "file"].map(|name| values.remove(name));
    let rows = match given {
        [Some(table), None, None] => {
            let (schema, name) = table
                .split_once('.')
                .filter(|(schema, name)| !schema.is_empty() && !name.is_empty())
                .context("--table needs the schema too: <schema.table>")?;
            Rows::Table {
                schema: schema.to_owned(),
                name: name.to_owned(),
            }
        }
        [None, Some(sql), None] => Rows::Query(Script::Text(sql)),
        [None, None, Some(path)] => Rows::Query(Script::File(path)),
        _ => bail!("give one of --table, --query and --file\n{USAGE}"),
    };
    Ok(Export {
        source: source.to_owned(),
        rows,
        to: values.remove("to").context("--to is missing")?.into(),
        format: values.remove("format"),
        overwrite,
    })
}

fn new_source(
    name: &str,
    values: &mut BTreeMap<&str, String>,
    no_password: bool,
) -> anyhow::Result<NewSource> {
    let engine = values.remove("engine").context("--engine is missing")?;
    let driver = bundled_drivers()
        .find(|driver| engine_name(driver.engine) == engine)
        .with_context(|| format!("unknown engine\n{USAGE}"))?;
    let port = values.remove("port").map(|port| port.parse());
    let ssl_mode = values.remove("ssl-mode").map(|mode| mode.parse());
    Ok(NewSource {
        name: name.to_owned(),
        driver,
        host: values.remove("host"),
        port: port.transpose().context("--port is not a port number")?,
        database: values.remove("database"),
        user: values.remove("user"),
        ssl_mode: ssl_mode.transpose()?,
        root_cert: values.remove("root-cert"),
        no_password,
    })
}

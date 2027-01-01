//! What the command line asks for. An argument that is refused is never repeated whole:
//! it may be a password.

use std::collections::BTreeMap;

use anyhow::{Context, bail, ensure};
use df_core::connection::{BundledDriver, bundled_drivers};
use df_driver_api::{Engine, SslMode};

pub const USAGE: &str = "\
Usage:
  dataforge-cli sources list [--json]
  dataforge-cli sources add <name> --engine <engine> [--host <host>] [--port <port>]
                [--database <database>] [--user <user>] [--ssl-mode <mode>]
                [--no-password] [--json]
  dataforge-cli sources test <name> [--json]

Engines: postgres, mysql, mariadb, sqlite, sqlserver, mongodb, redis
SSL modes: disable, require, verify-ca, verify-full
The database of SQLite is its file.";

/// The options that take a value.
const VALUES: [&str; 6] = ["engine", "host", "port", "database", "user", "ssl-mode"];

pub struct Arguments {
    pub command: Command,
    pub json: bool,
}

pub enum Command {
    Help,
    List,
    Add(NewSource),
    Test { name: String },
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
    let (mut json, mut no_password) = (false, false);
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
            "json" if value.is_none() => json = true,
            "no-password" if value.is_none() => no_password = true,
            _ => {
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

    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match words[..] {
        ["sources", "add", name] => {
            return Ok(Arguments {
                command: Command::Add(new_source(name, values, no_password)?),
                json,
            });
        }
        ["sources", "list"] => Command::List,
        ["sources", "test", name] => Command::Test {
            name: name.to_owned(),
        },
        _ => bail!("{USAGE}"),
    };
    ensure!(
        values.is_empty() && !no_password,
        "only `sources add` takes options other than --json"
    );
    Ok(Arguments { command, json })
}

fn help() -> Arguments {
    Arguments {
        command: Command::Help,
        json: false,
    }
}

fn new_source(
    name: &str,
    mut values: BTreeMap<&str, String>,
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
        no_password,
    })
}

//! The application log of a run, and whether secrets stayed out of it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, ensure};
use df_core::ParamValues;
use forge_secrets::SecretStore;

use super::Check;
use crate::env::Env;

#[derive(Debug)]
pub struct LogCapture {
    directory: &'static Path,
    password: String,
}

impl LogCapture {
    /// Starts logging, if it has not started yet. `password` is the connection password
    /// the case names; it must be the data source's, or the check would prove nothing.
    pub fn start(env: &Env, password: &str) -> Result<Self> {
        let reference = env.default_profile().password;
        let actual = match &reference {
            Some(reference) => env.secrets.get(reference)?,
            None => None,
        };
        ensure!(
            actual.as_deref().map(String::as_str) == Some(password),
            "the case's `password` is not the data source's password"
        );
        Ok(Self {
            directory: directory()?,
            password: password.to_owned(),
        })
    }

    /// Passes when the log has the event of a run and no file in the log directory has
    /// the text of `statement`, a bound value or the password.
    pub fn keeps_out(&self, statement: &str, values: &ParamValues) -> Result<Check> {
        let mut log = String::new();
        for entry in fs::read_dir(self.directory)? {
            log.push_str(&String::from_utf8_lossy(&fs::read(entry?.path())?));
        }
        let logged = log.contains("statement run");
        let leaked_statement = log.contains(statement);
        let leaked_values = values
            .values()
            .flatten()
            .filter(|value| log.contains(value.as_str()))
            .count();
        let leaked_password = log.contains(&self.password);
        Ok(Check::new(
            logged && !leaked_statement && leaked_values == 0 && !leaked_password,
            format!(
                "run logged: {logged}; statement text in the log: {leaked_statement}; \
                 bound values in the log: {leaked_values}; password in the log: {leaked_password}"
            ),
        ))
    }
}

/// The process's log directory, set up on first use: a process has one subscriber.
fn directory() -> Result<&'static Path> {
    static DIRECTORY: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| start_log().map_err(|err| format!("{err:#}")))
        .as_deref()
        .map_err(|err| anyhow!("{err}"))
}

fn start_log() -> Result<PathBuf> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let directory =
        std::env::temp_dir().join(format!("df-conformance-log-{}-{nanos}", std::process::id()));
    forge_log::init(&directory, "dataforge.log").context("cannot start the log")?;
    Ok(directory)
}

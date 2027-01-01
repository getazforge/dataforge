//! The commands, with passwords in memory instead of the keychain, and the real binary on
//! what needs no password. A server's tests run when its `DF_TEST_*_PORT` is set.

// The helpers outside the test functions need these.
#![allow(clippy::unwrap_used)]

mod export;
mod query;
mod sources;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use df_cli::Console;
use df_core::connection::{Asked, ProfileStore};
use df_driver_api::Engine;
use forge_secrets::{MemoryStore, Secret};
use serde_json::Value;

const PASSWORD: &str = "Audit_pass1!";

/// An empty configuration folder, and the keychain that goes with it.
struct Home {
    folder: PathBuf,
    keychain: Arc<MemoryStore>,
}

/// What a command printed. `error` is the text of its failure.
#[derive(Debug)]
struct Ran {
    output: String,
    remarks: String,
    error: Option<String>,
}

impl Home {
    fn new(test: &str) -> Self {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{test}"));
        // Left by an earlier run, or not there.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self {
            folder,
            keychain: Arc::default(),
        }
    }

    /// As a new process opens it.
    fn store(&self) -> ProfileStore {
        ProfileStore::in_config_dir(&self.folder.join("dataforge"), self.keychain.clone())
    }

    /// Runs a command with `input` on standard input. `type_name` answers the question
    /// about production.
    async fn run_on(
        &self,
        arguments: &[&str],
        input: &str,
        password: impl FnOnce(&Asked<'_>) -> io::Result<Secret>,
        type_name: &mut dyn FnMut(&str) -> io::Result<String>,
    ) -> Ran {
        let arguments = arguments.iter().map(|text| (*text).to_owned()).collect();
        let (mut output, mut remarks) = (Vec::new(), Vec::new());
        let mut password = Some(password);
        let console = Console {
            input: &mut input.as_bytes(),
            output: &mut output,
            remarks: &mut remarks,
            password: &mut |name| password.take().unwrap()(name),
            type_name,
        };
        let ran = df_cli::run(arguments, &self.store(), console).await;
        Ran {
            output: String::from_utf8(output).unwrap(),
            remarks: String::from_utf8(remarks).unwrap(),
            error: ran.err(),
        }
    }

    /// The answer of a command, or its error.
    async fn run_with(
        &self,
        arguments: &[&str],
        password: impl FnOnce(&Asked<'_>) -> io::Result<Secret>,
    ) -> Result<String, String> {
        let ran = self
            .run_on(arguments, "", password, &mut |_| panic!("asked for a name"))
            .await;
        match ran.error {
            None => Ok(ran.output.trim_end().to_owned()),
            Some(error) => Err(error.strip_prefix("error: ").unwrap().to_owned()),
        }
    }

    /// Runs a command that must not ask for a password.
    async fn run(&self, arguments: &[&str]) -> Result<String, String> {
        self.run_with(arguments, |_| panic!("asked for a password"))
            .await
    }

    async fn json(&self, arguments: &[&str]) -> Value {
        let answer = self.run(&[arguments, &["--json"]].concat()).await.unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    /// Saves the test server of `engine` as `name` and returns its password; `None` when
    /// it is not to be used.
    async fn add_server(&self, name: &str, engine: Engine) -> Option<String> {
        let (word, prefix, user) = match engine {
            Engine::Postgres => ("postgres", "PG", "audit"),
            Engine::MySql => ("mysql", "MYSQL", "audit"),
            Engine::SqlServer => ("sqlserver", "MSSQL", "sa"),
            Engine::MongoDb => ("mongodb", "MONGO", "audit"),
            other => panic!("no test server for {other}"),
        };
        let variable = |what: &str| std::env::var(format!("DF_TEST_{prefix}_{what}"));
        let Ok(port) = variable("PORT") else {
            println!("DF_TEST_{prefix}_PORT is not set; skipped");
            return None;
        };
        let user = variable("USER").unwrap_or_else(|_| user.to_owned());
        let password = variable("PASSWORD").unwrap_or_else(|_| PASSWORD.to_owned());
        let add = format!(
            "sources add {name} --engine {word} --host 127.0.0.1 --port {port} \
             --database shop --user {user}"
        );
        let add: Vec<&str> = add.split_whitespace().collect();
        self.run_with(&add, typed(&password)).await.unwrap();
        Some(password)
    }

    /// The real binary. Only Linux takes the folder from a variable of its own.
    #[cfg(target_os = "linux")]
    fn binary(&self, arguments: &[&str]) -> std::process::Command {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_dataforge-cli"));
        command.env("XDG_CONFIG_HOME", &self.folder).args(arguments);
        command
    }
}

fn typed(password: &str) -> impl FnOnce(&Asked<'_>) -> io::Result<Secret> {
    let password = Secret::new(password.to_owned());
    move |_| Ok(password)
}

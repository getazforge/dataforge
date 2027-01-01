//! The commands, with passwords in memory instead of the keychain, and the real binary on
//! what needs no password. PostgreSQL runs when `DF_TEST_PG_PORT` is set.

// The helpers outside the test functions need these.
#![allow(clippy::unwrap_used)]

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use df_core::connection::{AiAccess, PasswordStorage, ProfileStore};
use df_driver_api::{Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretStore};
use serde_json::{Value, json};

const PASSWORD: &str = "Audit_pass1!";

/// An empty configuration folder, and the keychain that goes with it.
struct Home {
    folder: PathBuf,
    keychain: Arc<MemoryStore>,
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

    async fn run_with(
        &self,
        arguments: &[&str],
        prompt: impl FnOnce(&str) -> io::Result<Secret>,
    ) -> Result<String, String> {
        let arguments = arguments.iter().map(|text| (*text).to_owned()).collect();
        let answer = df_cli::run(arguments, &self.store(), prompt).await;
        answer.map_err(|error| format!("{error:#}"))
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
}

fn typed(password: &str) -> impl FnOnce(&str) -> io::Result<Secret> {
    let password = Secret::new(password.to_owned());
    move |_| Ok(password)
}

#[tokio::test]
async fn adds_lists_and_tests_a_sqlite_file() {
    let home = Home::new("sqlite");
    let empty = home.run(&["sources", "list"]).await.unwrap();
    assert_eq!(empty, "NAME  ENGINE  HOST  PORT  DATABASE  USER");

    let file = home.folder.join("shop.sqlite");
    std::fs::write(&file, []).unwrap();
    let file = file.to_str().unwrap();
    let database = format!("--database={file}");
    let add = ["sources", "add", "Shop", "--engine", "sqlite", &database];
    assert_eq!(home.run(&add).await.unwrap(), "Added Shop");

    let listed = json!({"sources": [{
        "name": "Shop", "engine": "sqlite", "host": null, "port": null,
        "database": file, "user": null,
    }]});
    assert_eq!(home.json(&["sources", "list"]).await, listed);
    let tested = home.json(&["sources", "test", "Shop"]).await;
    assert_eq!(tested["product"], "SQLite");
    assert_eq!(tested["encrypted"], Value::Null);

    let again = home.run(&add).await.unwrap_err();
    assert_eq!(again, "there is already a connection called `Shop`");
}

#[tokio::test]
async fn a_relative_sqlite_file_is_saved_from_the_root() {
    let home = Home::new("relative");
    let add = "sources add Shop --engine sqlite --database shop.sqlite";
    let add: Vec<&str> = add.split(' ').collect();
    home.run(&add).await.unwrap();
    let saved = home.store().load("Shop").unwrap();
    let wanted = std::env::current_dir().unwrap().join("shop.sqlite");
    assert_eq!(saved.profile.config.database, wanted.to_str().unwrap());
}

#[tokio::test]
async fn a_server_is_saved_as_the_app_saves_it() {
    let home = Home::new("server");
    let add = "sources add far --engine postgres --host db.example --database shop --user ann";
    let add: Vec<&str> = add.split(' ').collect();
    let asked = |name: &str| {
        assert_eq!(name, "far");
        Ok(Secret::new(PASSWORD.to_owned()))
    };
    let answer = home.run_with(&add, asked).await.unwrap();
    assert!(!answer.contains(PASSWORD));

    let saved = home.store().load("far").unwrap();
    assert_eq!(saved.storage, PasswordStorage::Keychain);
    assert_eq!(saved.ai_access, AiAccess::Off);
    let config = &saved.profile.config;
    assert_eq!((config.engine, config.port), (Engine::Postgres, 5432));
    assert_eq!(config.user.as_deref(), Some("ann"));
    // The default of a server across a network.
    assert_eq!(config.ssl_mode, SslMode::VerifyFull { root_cert: None });
    let reference = saved.profile.password.unwrap();
    let kept = home.keychain.get(&reference).unwrap().unwrap();
    assert_eq!(kept.as_str(), PASSWORD);
    let profiles = home.folder.join("dataforge/profiles");
    for file in std::fs::read_dir(profiles).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!text.contains(PASSWORD), "{text}");
    }
    let listed = home.run(&["sources", "list"]).await.unwrap();
    assert_eq!(
        listed,
        "NAME  ENGINE    HOST        PORT  DATABASE  USER\n\
         far   postgres  db.example  5432  shop      ann"
    );
}

#[tokio::test]
async fn no_password_is_kept_when_none_is_given() {
    let home = Home::new("none");
    let local = ["sources", "add", "local", "--engine", "sqlserver"];
    home.run(&[&local[..], &["--no-password"]].concat())
        .await
        .unwrap();
    let saved = home.store().load("local").unwrap().profile;
    assert_eq!(saved.password, None);
    assert_eq!(saved.config.host, "localhost");
    assert_eq!(saved.config.port, 1433);

    let empty = ["sources", "add", "empty", "--engine", "redis"];
    home.run_with(&empty, typed("")).await.unwrap();
    assert_eq!(home.store().load("empty").unwrap().profile.password, None);

    let closed = ["sources", "add", "closed", "--engine", "redis"];
    let no_terminal = |_: &str| Err(io::Error::other("no terminal"));
    let error = home.run_with(&closed, no_terminal).await.unwrap_err();
    assert!(error.contains("no terminal"), "{error}");
    assert!(home.store().load("closed").is_err());
}

#[tokio::test]
async fn what_cannot_be_saved_is_refused_before_asking() {
    let home = Home::new("refused");
    for (arguments, words) in [
        ("add a", "--engine is missing"),
        ("add a --engine oracle", "unknown engine"),
        ("add a --engine sqlite", "needs the database file"),
        ("add a --engine sqlite --database f --user u", "no host"),
        ("add a --engine postgres --host=", "needs a host"),
        ("add a --engine postgres --host x://u:hush@h", "Not a host"),
        ("add a --engine postgres --port 70000", "not a port number"),
        ("add a --engine mysql --ssl-mode require", "no SSL mode"),
        ("add a --engine postgres --ssl-mode prefer", "not supported"),
        ("add a --engine postgres --user --host h", "needs a value"),
        ("add a --engine postgres --engine mysql", "given twice"),
        ("add a --engine postgres --password=hush", "unknown option"),
        ("add a --engine postgres --password hush", "unknown option"),
        ("add a hush --engine postgres", "Usage"),
        ("list --user hush", "only `sources add`"),
        ("test a", "no connection called `a`"),
        ("", "Usage"),
    ] {
        let arguments: Vec<&str> = ["sources"]
            .into_iter()
            .chain(arguments.split_whitespace())
            .collect();
        let error = home.run(&arguments).await.unwrap_err();
        assert!(error.contains(words), "{arguments:?}: {error}");
        assert!(!error.contains("hush"), "{arguments:?}: {error}");
    }
    assert!(home.store().load_all().unwrap().is_empty());
}

#[tokio::test]
async fn tests_a_postgres_with_the_saved_password() {
    let variable = |what: &str| std::env::var(format!("DF_TEST_PG_{what}"));
    let Ok(port) = variable("PORT") else {
        println!("DF_TEST_PG_PORT is not set; skipped");
        return;
    };
    let user = variable("USER").unwrap_or_else(|_| "audit".to_owned());
    let password = variable("PASSWORD").unwrap_or_else(|_| PASSWORD.to_owned());
    let home = Home::new("postgres");
    let add = format!(
        "sources add pg --engine postgres --host 127.0.0.1 --port {port} --database shop \
         --user {user}"
    );
    let add: Vec<&str> = add.split_whitespace().collect();
    home.run_with(&add, typed(&password)).await.unwrap();

    let tested = home.json(&["sources", "test", "pg"]).await;
    assert_eq!(tested["product"], "PostgreSQL");
    assert!(!tested["version"].as_str().unwrap().is_empty());
    assert_eq!(tested["encrypted"], false);
    assert_eq!(tested["ssh_tunnel"], false);
    let text = home.run(&["sources", "test", "pg"]).await.unwrap();
    assert!(text.ends_with("\nnot encrypted"), "{text}");

    // One that is not kept is asked for.
    let store = home.store();
    store
        .set_storage("pg", PasswordStorage::Never, None)
        .unwrap();
    let test = ["sources", "test", "pg"];
    home.run_with(&test, typed(&password)).await.unwrap();
    let wrong = home.run_with(&test, typed("wrong")).await.unwrap_err();
    assert!(wrong.contains("authentication"), "{wrong}");
}

/// Only Linux takes the folder from a variable of its own.
#[cfg(target_os = "linux")]
#[test]
fn the_binary_answers_on_stdout_and_fails_on_stderr() {
    let home = Home::new("binary");
    let run = |arguments: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_dataforge-cli"))
            .env("XDG_CONFIG_HOME", &home.folder)
            .args(arguments)
            .output()
            .unwrap()
    };
    let add = "sources add local --engine redis --no-password --json";
    let added = run(&add.split(' ').collect::<Vec<_>>());
    assert!(added.status.success(), "{added:?}");
    assert_eq!(added.stdout, b"{\"added\":\"local\"}\n");
    assert!(home.store().load("local").is_ok());

    let missing = run(&["sources", "test", "missing", "--json"]);
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    let error = String::from_utf8(missing.stderr).unwrap();
    assert_eq!(error, "error: there is no connection called `missing`\n");
}

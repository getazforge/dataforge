use std::io;

use df_core::connection::{AiAccess, Asked, PasswordStorage, SecretKind};
use df_core::connection_form::DataSourceEditor;
use df_core::{SshAuth, SshConfig};
use df_driver_api::{Engine, SslMode};
use forge_secrets::{Secret, SecretStore};
use serde_json::{Value, json};

use super::{Home, PASSWORD, typed};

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
    let asked = |asked: &Asked<'_>| {
        assert_eq!(
            (asked.kind, asked.connection),
            (SecretKind::Password, "far")
        );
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
async fn a_ca_file_is_saved_from_the_root() {
    let home = Home::new("root-cert");
    // A file of the folder the tests run in, named as it is from there.
    let wanted = std::env::current_dir().unwrap().join("Cargo.toml");
    // Picked, and the default of a server across a network.
    for (name, options) in [
        ("picked", "--ssl-mode verify-ca"),
        ("default", "--host db.example"),
    ] {
        let add = format!(
            "sources add {name} --engine postgres {options} --root-cert Cargo.toml --no-password"
        );
        home.run(&add.split(' ').collect::<Vec<_>>()).await.unwrap();
        let root_cert = Some(wanted.clone());
        let mode = match name {
            "picked" => SslMode::VerifyCa { root_cert },
            _ => SslMode::VerifyFull { root_cert },
        };
        let saved = home.store().load(name).unwrap();
        assert_eq!(saved.profile.config.ssl_mode, mode);
    }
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
    let no_terminal = |_: &Asked<'_>| Err(io::Error::other("no terminal"));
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
        (
            "add a --engine postgres --root-cert Cargo.toml",
            "verify-ca or verify-full",
        ),
        (
            "add a --engine postgres --ssl-mode require --root-cert Cargo.toml",
            "verify-ca or verify-full",
        ),
        (
            "add a --engine postgres --ssl-mode verify-full --root-cert hush.pem",
            "no file",
        ),
        ("list --root-cert hush", "does not take --root-cert"),
        ("add a --engine postgres --user --host h", "needs a value"),
        ("add a --engine postgres --engine mysql", "given twice"),
        ("add a --engine postgres --password=hush", "unknown option"),
        ("add a --engine postgres --password hush", "unknown option"),
        ("add a hush --engine postgres", "Usage"),
        ("list --user hush", "does not take --user"),
        ("list --write", "does not take --write"),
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
    let home = Home::new("postgres");
    let Some(password) = home.add_server("pg", Engine::Postgres).await else {
        return;
    };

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
        .set_storage("pg", SecretKind::Password, PasswordStorage::Never, None)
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
    let run = |arguments: &[&str]| home.binary(arguments).output().unwrap();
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

#[tokio::test]
async fn the_bastions_password_is_asked_for_and_never_shown() {
    let home = Home::new("ssh");
    let add = "sources add far --engine postgres --no-password";
    let add: Vec<&str> = add.split(' ').collect();
    home.run(&add).await.unwrap();
    let store = home.store();
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let (id, _) = editor.sources().next().unwrap();
    let server = SshConfig {
        host: "127.0.0.1".to_owned(),
        // Nothing listens there.
        port: 1,
        user: "jump".to_owned(),
        auth: SshAuth::Password,
        known_hosts: "known_hosts".into(),
    };
    editor.set_ssh(id, Some(server)).unwrap();
    let kind = SecretKind::SshPassword;
    editor
        .set_storage(id, kind, PasswordStorage::Never)
        .unwrap();
    editor.apply(&store).unwrap();

    let asked = |asked: &Asked<'_>| {
        assert_eq!((asked.kind, asked.connection), (kind, "far"));
        Ok(Secret::new(PASSWORD.to_owned()))
    };
    let test = ["sources", "test", "far"];
    let error = home.run_with(&test, asked).await.unwrap_err();
    assert!(error.contains("SSH"), "{error}");
    assert!(!error.contains(PASSWORD), "{error}");
    let listed = home.run(&["sources", "list", "--json"]).await.unwrap();
    assert!(!listed.contains(PASSWORD), "{listed}");
}

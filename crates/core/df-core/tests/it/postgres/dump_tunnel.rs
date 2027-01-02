//! Real dumps and a restore, which need `pg_dump` and `psql` on `PATH`. The one through an
//! SSH bastion runs when `DF_TEST_SSH_PORT` is set (locally the `dfaudit-sshd` container
//! works) and the direct ones when `DF_TEST_PG_PORT` is; each is skipped otherwise.
//!
//! Variables: `DF_TEST_SSH_PORT` and `DF_TEST_SSH_KEY` (the bastion on 127.0.0.1, user
//! `tunnel`, and the private key it accepts, which has no passphrase);
//! `DF_TEST_SSH_PASSWORD` (that user's password); `DF_TEST_PG_PORT` (the server on 127.0.0.1,
//! for the direct ones); `DF_TEST_PG_HOST` (as the bastion or, for the direct ones, this
//! machine sees it), `DF_TEST_PG_USER`, `DF_TEST_PG_PASSWORD`, `DF_TEST_PG_DB`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use df_core::connection::{
    AiAccess, KeptSecret, PasswordStorage, ProfileStore, SavedProfile, SecretKind,
};
use df_core::dump::{self, DumpFormat, DumpOptions, RestoreOptions};
use df_core::{ConnectionProfile, CoreError, SshAuth, SshConfig, SshError, open_session};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode};
use df_driver_postgres::connect;
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn key_file() -> PathBuf {
    std::env::var_os("DF_TEST_SSH_KEY")
        .expect("DF_TEST_SSH_KEY names the private key")
        .into()
}

pub(super) fn profile(ssh_port: Option<&str>, dir: &Path) -> (ConnectionProfile, MemoryStore) {
    let secrets = MemoryStore::default();
    let reference = SecretRef::new("test");
    // The bastion's server and the one reached directly come seeded with different accounts.
    let [host, user, password, database] = match ssh_port {
        Some(_) => ["pg-a", "audit", "Audit_pass1!", "shop"],
        None => ["127.0.0.1", "postgres", "postgres", "postgres"],
    };
    let password = var("DF_TEST_PG_PASSWORD", password);
    secrets.set(&reference, Secret::new(password)).unwrap();
    let profile = ConnectionProfile {
        config: ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Postgres,
            host: var("DF_TEST_PG_HOST", host),
            host_addr: None,
            port: 5432,
            database: var("DF_TEST_PG_DB", database),
            user: Some(var("DF_TEST_PG_USER", user)),
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: Some(reference),
        application_name: None,
        ssh: ssh_port.map(|port| {
            SshConfig {
                host: "127.0.0.1".to_owned(),
                port: port.parse().expect("DF_TEST_SSH_PORT is a port number"),
                user: "tunnel".to_owned(),
                auth: SshAuth::KeyFile(key_file()),
                known_hosts: dir.join("known_hosts"),
            }
            .into()
        }),
        ddl: None,
    };
    (profile, secrets)
}

#[tokio::test]
async fn pg_dump_reaches_the_database_through_the_bastion() {
    let Ok(ssh_port) = std::env::var("DF_TEST_SSH_PORT") else {
        eprintln!("DF_TEST_SSH_PORT is not set; skipping");
        return;
    };
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dump_tunnel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut profile, secrets) = profile(Some(&ssh_port), &dir);
    let file = dir.join("schema.sql");
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", &file);

    let first = dump::dump(&profile, &secrets, &options, &mut |_| {}).await;
    let Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) = first else {
        panic!("expected an unknown host key, got {first:?}");
    };
    unknown.accept().unwrap();

    let run = dump::dump(&profile, &secrets, &options, &mut |_| {})
        .await
        .unwrap();
    assert!(
        run.command_line
            .contains(&format!("--host={}", profile.config.host)),
        "{}",
        run.command_line
    );
    let script = std::fs::read_to_string(&file).unwrap();
    assert!(script.contains("CREATE TABLE catalog.products"));

    // Nothing listens there, so the bastion cannot reach it.
    profile.config.port = 1;
    let unreachable = dump::dump(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(
        matches!(unreachable, Err(CoreError::Ssh(SshError::Forward { .. }))),
        "{unreachable:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// How to enter the bastion, and the right secret: its password, or the passphrase of a copy
/// of the key made for this run.
fn with_secrets(dir: &Path) -> [(SshAuth, String); 2] {
    let (key, passphrase) = (dir.join("encrypted"), "made for the run");
    std::fs::copy(key_file(), &key).unwrap();
    let encrypted = Command::new("ssh-keygen")
        .args(["-q", "-p", "-P", "", "-N", passphrase, "-f"])
        .arg(&key)
        .status();
    assert!(encrypted.expect("ssh-keygen runs").success());
    [
        (
            SshAuth::Password,
            var("DF_TEST_SSH_PASSWORD", "Audit_pass1!"),
        ),
        (SshAuth::KeyFile(key), passphrase.to_owned()),
    ]
}

#[tokio::test]
async fn a_dump_and_a_restore_enter_the_bastion_with_a_password_or_a_passphrase() {
    let Ok(ssh_port) = std::env::var("DF_TEST_SSH_PORT") else {
        eprintln!("DF_TEST_SSH_PORT is not set; skipping");
        return;
    };
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dump_ssh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (kind, (auth, secret)) in with_secrets(&dir).into_iter().enumerate() {
        let (mut profile, secrets) = profile(Some(&ssh_port), &dir);
        let reference = SecretRef::new("bastion");
        secrets.set(&reference, Secret::new(secret)).unwrap();
        let ssh = profile.ssh.as_mut().expect("it has a bastion");
        ssh.server.auth = auth;
        ssh.server.known_hosts = dir.join(format!("known_hosts-{kind}"));
        ssh.secret = Some(KeptSecret {
            reference,
            storage: PasswordStorage::Keychain,
        });
        let execute = async |profile: &ConnectionProfile, sql: &str| {
            let mut session = open_session(profile, &secrets).await?;
            session.execute(sql, 1).await.map_err(CoreError::from)
        };
        let unknown = execute(&profile, "select 1").await;
        let Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) = unknown else {
            panic!("expected an unknown host key, got {unknown:?}");
        };
        unknown.accept().unwrap();

        let database = format!("df_ssh_{}_{kind}", std::process::id());
        let create = format!("create database {database}");
        execute(&profile, &create).await.unwrap();
        let mut own = profile.clone();
        own.config.database.clone_from(&database);
        let restored = async {
            execute(&own, "create table kept as select 7 as id").await?;
            let file = dir.join(format!("{database}.sql"));
            let options = DumpOptions::new(DumpFormat::Plain, "public", &file);
            dump::dump(&own, &secrets, &options, &mut |_| {}).await?;
            // The dump creates the schema too.
            execute(&own, "drop schema public cascade").await?;
            let options = RestoreOptions::new(DumpFormat::Plain, &database, &file);
            dump::restore(&own, &secrets, &options, &mut |_| {}).await?;
            execute(&own, "select id from kept").await
        }
        .await;
        // Also when something failed.
        let drop = format!("drop database {database} with (force)");
        execute(&profile, &drop).await.unwrap();
        restored.unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_wrong_ssh_secret_is_asked_for_again_and_never_told() {
    let Ok(ssh_port) = std::env::var("DF_TEST_SSH_PORT") else {
        eprintln!("DF_TEST_SSH_PORT is not set; skipping");
        return;
    };
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wrong_ssh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (auth, secret) in with_secrets(&dir) {
        // A store of its own for each: nothing is kept from the other.
        let store = ProfileStore::new(dir.join("profiles"), Arc::new(MemoryStore::default()));
        let (mut profile, _) = profile(Some(&ssh_port), &dir);
        let ssh = profile.ssh.as_mut().expect("it has a bastion");
        ssh.server.auth = auth;
        let kind = ssh.secret_kind().expect("it takes a secret");
        ssh.secret = Some(KeptSecret {
            reference: SecretRef::new(format!("{kind:?}")),
            storage: PasswordStorage::Session,
        });
        let saved = SavedProfile {
            profile,
            storage: PasswordStorage::Session,
            ai_access: AiAccess::Off,
        };
        let connect = async |store: &ProfileStore, typed: &str| {
            store
                .with_secrets(
                    &saved,
                    |asked| {
                        Some(Secret::new(match asked.kind {
                            SecretKind::Password => var("DF_TEST_PG_PASSWORD", "Audit_pass1!"),
                            _ => typed.to_owned(),
                        }))
                    },
                    async |secrets| open_session(&saved.profile, &secrets).await,
                )
                .await
        };
        let first = ProfileStore::new(dir.join("profiles"), Arc::new(MemoryStore::default()));
        if let Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) =
            connect(&first, &secret).await
        {
            unknown.accept().unwrap();
        }

        let error = connect(&store, "hunter2").await.expect_err("it is wrong");
        assert!(
            matches!(
                error,
                CoreError::Ssh(
                    SshError::PasswordRejected { .. } | SshError::WrongPassphrase { .. }
                )
            ),
            "{error:?}"
        );
        assert!(!format!("{error} {error:?}").contains("hunter2"));
        assert_eq!(store.to_ask(&saved), [kind]);
        connect(&store, &secret).await.expect("it is right");
        assert_eq!(store.to_ask(&saved), []);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn pg_dump_takes_the_connections_properties() {
    let Ok(pg_port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return;
    };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("dump_properties-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut profile, secrets) = profile(None, &dir);
    profile.config.port = pg_port.parse().expect("DF_TEST_PG_PORT is a port number");
    let property = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    profile.config.properties = vec![
        property("connect_timeout", "5"),
        property("search_path", "catalog, public"),
    ];
    let file = dir.join("schema.sql");
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", &file);

    let run = dump::dump(&profile, &secrets, &options, &mut |_| {})
        .await
        .unwrap();
    assert!(
        run.command_line.contains("connect_timeout=5"),
        "{}",
        run.command_line
    );
    assert_eq!(run.overridden, ["search_path"]);
    let script = std::fs::read_to_string(&file).unwrap();
    assert!(script.contains("CREATE TABLE catalog.products"));

    // The server refuses the session, so the setting reached it.
    profile.config.properties = vec![property("timezone", "No/Such_Zone")];
    std::fs::write(&file, "older dump").unwrap();
    let refused = dump::dump(&profile, &secrets, &options, &mut |_| {}).await;
    let Err(CoreError::ToolFailed(run)) = refused else {
        panic!("expected a failed tool, got {refused:?}");
    };
    assert!(run.stderr.contains("No/Such_Zone"), "{}", run.stderr);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "older dump");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_script_that_creates_its_database_is_restored_into_the_one_it_names() {
    let Ok(pg_port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return;
    };
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("dump_connect-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut profile, secrets) = profile(None, &dir);
    profile.config.port = pg_port.parse().expect("DF_TEST_PG_PORT is a port number");
    let database = format!("df Restore {}", std::process::id());
    let drop = format!("drop database if exists \"{database}\" with (force)");
    // Where the dump is restored from, which it is not to touch.
    profile.config.database = "postgres".to_owned();
    let mut server = session(&profile).await;
    let mut run = async |sql: &str| server.execute(sql, 1).await.map(|_| ());
    run(&drop).await.unwrap();
    run(&format!("create database \"{database}\""))
        .await
        .unwrap();

    let restored = async {
        let mut source = profile.clone();
        source.config.database.clone_from(&database);
        let table = "create table restored as select 1 as id";
        session(&source).await.execute(table, 1).await?;
        let mut options = DumpOptions::new(DumpFormat::Plain, "", dir.join("all.sql"));
        options.schemas.clear();
        options.create_database = true;
        dump::dump(&source, &secrets, &options, &mut |_| {}).await?;
        run(&drop).await?;

        let mut options = RestoreOptions::new(DumpFormat::Plain, "postgres", &options.file);
        options.script = dump::read_script(Engine::Postgres, &options).await?;
        dump::restore(&profile, &secrets, &options, &mut |_| {}).await?;
        // Fails where the table is not.
        let read = "select id from restored";
        session(&source).await.execute(read, 1).await?;
        let elsewhere = session(&profile).await.execute(read, 1).await;
        Ok::<_, CoreError>((options.script, elsewhere.is_err()))
    }
    .await;
    // Also when the restore failed.
    run(&drop).await.unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    let (script, untouched) = restored.unwrap();
    let script = script.expect("psql restores it");
    assert_eq!(
        script.databases("postgres"),
        ["postgres", database.as_str()]
    );
    assert!(untouched);
}

async fn session(profile: &ConnectionProfile) -> impl Session + use<> {
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect(&profile.config, Some(&password)).await;
    session.expect("connects")
}

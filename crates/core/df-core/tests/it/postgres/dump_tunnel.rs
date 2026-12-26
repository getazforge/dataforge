//! A dump through a real SSH bastion. It runs when `DF_TEST_SSH_PORT` is set (locally the
//! `dfaudit-sshd` container works) and is skipped otherwise. It needs `pg_dump` on `PATH`.
//!
//! Variables: `DF_TEST_SSH_PORT` and `DF_TEST_SSH_KEY` (the bastion on 127.0.0.1, user
//! `tunnel`, and the private key it accepts); `DF_TEST_PG_HOST` (`pg-a`, as the bastion
//! sees it), `DF_TEST_PG_USER`, `DF_TEST_PG_PASSWORD`, `DF_TEST_PG_DB`.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::Path;

use df_core::dump::{self, DumpFormat, DumpOptions};
use df_core::{ConnectionProfile, CoreError, SshConfig, SshError};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn profile(ssh_port: &str, dir: &Path) -> (ConnectionProfile, MemoryStore) {
    let secrets = MemoryStore::default();
    let reference = SecretRef::new("test");
    let password = var("DF_TEST_PG_PASSWORD", "Audit_pass1!");
    secrets.set(&reference, Secret::new(password)).unwrap();
    let profile = ConnectionProfile {
        config: ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Postgres,
            host: var("DF_TEST_PG_HOST", "pg-a"),
            host_addr: None,
            port: 5432,
            database: var("DF_TEST_PG_DB", "shop"),
            user: Some(var("DF_TEST_PG_USER", "audit")),
            read_only: false,
            ssl_mode: SslMode::Disable,
        },
        password: Some(reference),
        application_name: None,
        ssh: Some(SshConfig {
            host: "127.0.0.1".to_owned(),
            port: ssh_port.parse().expect("DF_TEST_SSH_PORT is a port number"),
            user: "tunnel".to_owned(),
            key_file: std::env::var_os("DF_TEST_SSH_KEY")
                .expect("DF_TEST_SSH_KEY names the private key")
                .into(),
            known_hosts: dir.join("known_hosts"),
        }),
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
    let (mut profile, secrets) = profile(&ssh_port, &dir);
    let file = dir.join("schema.sql");
    let options = DumpOptions::new(DumpFormat::Plain, "catalog", &file);

    let first = dump::dump(&profile, &secrets, &options).await;
    let Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) = first else {
        panic!("expected an unknown host key, got {first:?}");
    };
    unknown.accept().unwrap();

    let run = dump::dump(&profile, &secrets, &options).await.unwrap();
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
    let unreachable = dump::dump(&profile, &secrets, &options).await;
    assert!(
        matches!(unreachable, Err(CoreError::Ssh(SshError::Forward { .. }))),
        "{unreachable:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

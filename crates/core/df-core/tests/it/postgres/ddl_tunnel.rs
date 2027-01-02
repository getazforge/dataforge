//! DDL generation through a real SSH bastion. It runs when `DF_TEST_SSH_PORT` is set
//! (locally the `dfaudit-sshd` container works) and is skipped otherwise. It needs the
//! conformance seed data.
//!
//! Variables: those of `dump_tunnel.rs`, and `DF_TEST_PG_PORT`, the same database's port
//! on 127.0.0.1, for the direct connection to compare with.

use std::path::Path;

use df_core::{
    ConnectionProfile, CoreError, SshAuth, SshConfig, SshError, open_session, schema_ddl, view_ddl,
};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

/// The profile that goes through the bastion.
pub(super) fn profile(ssh_port: &str, dir: &Path) -> (ConnectionProfile, MemoryStore) {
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
            read_only: true,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: Some(reference),
        application_name: None,
        ssh: Some(
            SshConfig {
                host: "127.0.0.1".to_owned(),
                port: ssh_port.parse().expect("DF_TEST_SSH_PORT is a port number"),
                user: "tunnel".to_owned(),
                auth: SshAuth::KeyFile(
                    std::env::var_os("DF_TEST_SSH_KEY")
                        .expect("DF_TEST_SSH_KEY names the private key")
                        .into(),
                ),
                known_hosts: dir.join("known_hosts"),
            }
            .into(),
        ),
        ddl: None,
    };
    (profile, secrets)
}

#[tokio::test]
async fn ddl_through_the_bastion_is_that_of_a_direct_connection() {
    let Ok(ssh_port) = std::env::var("DF_TEST_SSH_PORT") else {
        eprintln!("DF_TEST_SSH_PORT is not set; skipping");
        return;
    };
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ddl_tunnel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (tunneled, secrets) = profile(&ssh_port, &dir);
    let mut direct = tunneled.clone();
    direct.ssh = None;
    direct.config.host = "127.0.0.1".to_owned();
    direct.config.port = std::env::var("DF_TEST_PG_PORT")
        .expect("DF_TEST_PG_PORT is set with DF_TEST_SSH_PORT")
        .parse()
        .expect("DF_TEST_PG_PORT is a port number");

    let first = open_session(&tunneled, &secrets).await;
    let Err(CoreError::Ssh(SshError::UnknownHostKey(unknown))) = first else {
        panic!("expected an unknown host key, got {first:?}");
    };
    unknown.accept().unwrap();

    let mut tunneled = open_session(&tunneled, &secrets).await.unwrap();
    let mut direct = open_session(&direct, &secrets).await.unwrap();

    let script = schema_ddl(Engine::Postgres, tunneled.as_mut(), "sales")
        .await
        .unwrap();
    let expected = schema_ddl(Engine::Postgres, direct.as_mut(), "sales")
        .await
        .unwrap();
    assert!(script.contains("create table sales.orders"), "{script}");
    assert_eq!(script, expected);

    let view = view_ddl(
        Engine::Postgres,
        tunneled.as_mut(),
        "sales",
        "v_order_summary",
    )
    .await
    .unwrap();
    let expected = view_ddl(
        Engine::Postgres,
        direct.as_mut(),
        "sales",
        "v_order_summary",
    )
    .await
    .unwrap();
    assert!(view.contains("v_order_summary"), "{view}");
    assert_eq!(view, expected);
    std::fs::remove_dir_all(&dir).unwrap();
}

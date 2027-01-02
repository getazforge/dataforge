//! SSL modes. The `require`, `verify-ca` and `verify-full` tests need a server with TLS (locally the
//! `dfaudit-pg-b` container) and run when `DF_TEST_PG_TLS_PORT` is set; the refusal test
//! needs one without TLS and runs like the other driver tests, when `DF_TEST_PG_PORT` is
//! set.
//!
//! `verify-ca` and `verify-full` trust that server's certificate, `certs/server.crt` under
//! `DFAUDIT_HOME` (by default `~/.cache/dataforge-audit`). They dial 127.0.0.1.
//! `verify-full` checks the name `DF_TEST_PG_TLS_HOST` (`localhost`), which the
//! certificate has to carry and which need not resolve.
//!
//! The other variables are those of `driver.rs`.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, ExecOutcome, SslMode};
use df_driver_postgres::{PgSession, connect};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub(super) fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

pub(super) fn config(port: u16, ssl_mode: SslMode) -> ConnectionConfig {
    ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port,
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode,
        properties: Vec::new(),
        trusted_certificate: None,
    }
}

/// `None`, with the test skipped, when `port_variable` is not set.
async fn connect_to(
    port_variable: &str,
    ssl_mode: SslMode,
) -> Option<Result<PgSession, DriverError>> {
    let Ok(port) = std::env::var(port_variable) else {
        eprintln!("{port_variable} is not set; skipping");
        return None;
    };
    let port = port.parse().expect("a port number");
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    Some(connect(&config(port, ssl_mode), Some(&password)).await)
}

async fn tls_session() -> Option<PgSession> {
    let session = connect_to("DF_TEST_PG_TLS_PORT", SslMode::Require).await?;
    Some(session.expect("connects over TLS"))
}

async fn assert_encrypted(s: &mut PgSession) {
    use df_driver_api::Session as _;
    let sql = "select ssl from pg_stat_ssl where pid = pg_backend_pid()";
    let ExecOutcome::Rows(set) = s.execute(sql, 1).await.unwrap() else {
        panic!("expected rows");
    };
    assert_eq!(set.rows, [[Some("t".to_owned())]]);
}

#[tokio::test]
async fn require_encrypts_the_session() {
    let Some(mut s) = tls_session().await else {
        return;
    };
    assert_encrypted(&mut s).await;
}

fn server_certificate() -> PathBuf {
    let home = std::env::var_os("DFAUDIT_HOME").map_or_else(
        || PathBuf::from(var("HOME", "")).join(".cache/dataforge-audit"),
        PathBuf::from,
    );
    home.join("certs/server.crt")
}

/// `None`, with the test skipped, when there is no TLS server to verify.
async fn connect_as(host: &str, mode: SslMode) -> Option<Result<PgSession, DriverError>> {
    let Ok(port) = std::env::var("DF_TEST_PG_TLS_PORT") else {
        eprintln!("DF_TEST_PG_TLS_PORT is not set; skipping");
        return None;
    };
    let config = ConnectionConfig {
        host: host.to_owned(),
        host_addr: Some(Ipv4Addr::LOCALHOST.into()),
        ..config(port.parse().expect("a port number"), mode)
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    Some(connect(&config, Some(&password)).await)
}

async fn verify_full(host: &str, root_cert: PathBuf) -> Option<Result<PgSession, DriverError>> {
    let root_cert = Some(root_cert);
    connect_as(host, SslMode::VerifyFull { root_cert }).await
}

/// Fails unless the server's certificate was refused as untrusted, with its fingerprint.
fn assert_untrusted(result: Result<PgSession, DriverError>) {
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(err.message.contains("certificate is not trusted"), "{err}");
    let (_, fingerprint) = err.message.split_once("SHA-256 fingerprint ").unwrap();
    // 32 bytes in hexadecimal, 31 colons and the parenthesis.
    assert_eq!(fingerprint.len(), 96, "{err}");
}

async fn verify_ca(host: &str, root_cert: PathBuf) -> Option<Result<PgSession, DriverError>> {
    let root_cert = Some(root_cert);
    connect_as(host, SslMode::VerifyCa { root_cert }).await
}

fn other_certificate() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../df-driver-tls/tests/fixtures/other-ca.crt")
}

fn tls_host() -> String {
    var("DF_TEST_PG_TLS_HOST", "localhost")
}

#[tokio::test]
async fn verify_full_accepts_the_server_whose_certificate_is_the_ca_file() {
    let Some(result) = verify_full(&tls_host(), server_certificate()).await else {
        return;
    };
    let mut s = result.expect("the certificate is trusted");
    assert_encrypted(&mut s).await;
    // The cancel request opens its own connection: it needs the address and the name too.
    assert_cancels(s).await;
}

#[tokio::test]
async fn verify_full_refuses_a_certificate_of_another_authority() {
    let Some(result) = verify_full(&tls_host(), other_certificate()).await else {
        return;
    };
    assert_untrusted(result);
}

#[tokio::test]
async fn verifying_without_a_ca_file_refuses_what_the_system_does_not_trust() {
    for mode in [
        SslMode::VerifyFull { root_cert: None },
        SslMode::VerifyCa { root_cert: None },
    ] {
        let Some(result) = connect_as(&tls_host(), mode).await else {
            return;
        };
        assert_untrusted(result);
    }
}

#[tokio::test]
async fn verify_full_refuses_a_host_the_certificate_does_not_name() {
    let Some(result) = verify_full("db.invalid", server_certificate()).await else {
        return;
    };
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(
        err.message.contains("not for the host name `db.invalid`"),
        "{err}"
    );
}

#[tokio::test]
async fn verify_ca_accepts_a_name_the_certificate_does_not_carry() {
    let Some(result) = verify_ca("db.invalid", server_certificate()).await else {
        return;
    };
    let mut s = result.expect("the certificate is trusted");
    assert_encrypted(&mut s).await;
    assert_cancels(s).await;
}

#[tokio::test]
async fn verify_ca_refuses_a_certificate_of_another_authority() {
    let Some(result) = verify_ca("db.invalid", other_certificate()).await else {
        return;
    };
    assert_untrusted(result);
}

#[tokio::test]
async fn cancel_works_over_tls() {
    let Some(s) = tls_session().await else {
        return;
    };
    assert_cancels(s).await;
}

pub(super) async fn assert_cancels(mut s: PgSession) {
    use df_driver_api::Session as _;
    let canceller = s.canceller();
    let cancel = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel().await
    });
    let started = Instant::now();
    let err = s.execute("select pg_sleep(30)", 1).await.unwrap_err();
    cancel.await.unwrap().unwrap();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn require_refuses_a_server_without_tls() {
    let Some(result) = connect_to("DF_TEST_PG_PORT", SslMode::Require).await else {
        return;
    };
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    assert!(err.message.contains("does not support TLS"), "{err}");
}

/// A stand-in for a server whose `pg_hba.conf` has only `hostssl` rules.
#[tokio::test]
async fn disable_shows_why_a_tls_only_server_refused() {
    const REASON: &str = "no pg_hba.conf entry for host, no encryption";
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut startup = [0; 1024];
        assert!(socket.read(&mut startup).await.unwrap() > 0);
        // An ErrorResponse: its length, then tagged, NUL-terminated fields.
        let fields = format!("SFATAL\0VFATAL\0C28000\0M{REASON}\0\0");
        let length = u32::try_from(fields.len() + 4).unwrap();
        let mut reply = vec![b'E'];
        reply.extend_from_slice(&length.to_be_bytes());
        reply.extend_from_slice(fields.as_bytes());
        socket.write_all(&reply).await.unwrap();
    });

    let err = connect(&config(port, SslMode::Disable), Some("unused"))
        .await
        .unwrap_err();
    assert_eq!(err.message, REASON);
    assert_eq!(err.code.as_deref(), Some("28000"));
}

//! SSL modes. The `require` tests need a server with TLS (locally the `dfaudit-pg-b`
//! container) and run when `DF_TEST_PG_TLS_PORT` is set; the refusal test needs one
//! without TLS and runs like the other driver tests, when `DF_TEST_PG_PORT` is set.
//!
//! The other variables are those of `postgres.rs`.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::{Duration, Instant};

use df_driver_api::{ConnectionConfig, DriverError, Engine, ErrorKind, ExecOutcome, SslMode};
use df_driver_postgres::{PgSession, connect};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn config(port: u16, ssl_mode: SslMode) -> ConnectionConfig {
    ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        port,
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode,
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

#[tokio::test]
async fn require_encrypts_the_session() {
    use df_driver_api::Session as _;
    let Some(mut s) = tls_session().await else {
        return;
    };
    let sql = "select ssl from pg_stat_ssl where pid = pg_backend_pid()";
    let ExecOutcome::Rows(set) = s.execute(sql, 1).await.unwrap() else {
        panic!("expected rows");
    };
    assert_eq!(set.rows, [[Some("t".to_owned())]]);
}

#[tokio::test]
async fn cancel_works_over_tls() {
    use df_driver_api::Session as _;
    let Some(mut s) = tls_session().await else {
        return;
    };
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

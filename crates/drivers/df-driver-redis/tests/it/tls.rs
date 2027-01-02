//! TLS against the server of `DF_TEST_REDIS_PORT`, behind a front of the test's own that
//! speaks TLS to the driver with a certificate made for the run by `openssl`.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, Session as _, SslMode};
use df_driver_redis::{RedisSession, connect};
use df_test_tls::{Identity, Protocol, front};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::support::test_server;

/// Valid for `days`.
fn identity(name: &str, days: u32) -> Identity {
    Identity::new(folder(), &format!("redis-{name}"), days)
}

fn folder() -> &'static Path {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
}

/// A front of the test server; `None` skips the test.
async fn tls_server(identity: &Identity) -> Option<(ConnectionConfig, Arc<AtomicUsize>)> {
    let mut config = test_server()?;
    let upstream = format!("{}:{}", config.host, config.port);
    let (port, received) = front(identity, Protocol::Tls, upstream).await;
    // As through a tunnel: the address dialled is not the name that is checked.
    config.host = "localhost".into();
    config.host_addr = Some(Ipv4Addr::LOCALHOST.into());
    config.port = port;
    Some((config, received))
}

async fn open(config: &ConnectionConfig, mode: SslMode) -> Result<RedisSession, DriverError> {
    let config = ConnectionConfig {
        ssl_mode: mode,
        ..config.clone()
    };
    connect(&config, None).await
}

fn verify_full(root_cert: PathBuf) -> SslMode {
    SslMode::VerifyFull {
        root_cert: Some(root_cert),
    }
}

async fn assert_answers(mut session: RedisSession) {
    session.execute("PING", 1).await.expect("answers");
}

fn assert_refused(result: Result<RedisSession, DriverError>, reason: &str) {
    let err = result.expect_err("a refusal");
    assert_eq!(err.kind, ErrorKind::Connection, "{err}");
    assert!(err.message.contains(reason), "{err}");
}

#[tokio::test]
async fn a_trusted_server_is_connected_to_and_its_commands_stopped() {
    let identity = identity("trusted", 2);
    let Some((config, _)) = tls_server(&identity).await else {
        return;
    };
    for mode in [SslMode::Require, verify_full(identity.certificate.clone())] {
        assert_answers(open(&config, mode).await.expect("connects")).await;
    }
    let mode = verify_full(identity.certificate.clone());
    let mut session = open(&config, mode).await.expect("connects");
    // Stopping takes a second connection, which needs the same TLS.
    let canceller = session.canceller();
    let cancel = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel().await
    });
    let err = session.execute("BLPOP df_it:tls:none 30", 1).await;
    cancel.await.expect("runs").expect("cancels");
    assert_eq!(err.expect_err("stopped").kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn a_certificate_that_is_not_trusted_is_refused_before_anything_is_sent() {
    let identity_of_server = identity("untrusted", 2);
    let other = identity("other", 2);
    let Some((config, received)) = tls_server(&identity_of_server).await else {
        return;
    };
    for mode in [
        verify_full(other.certificate.clone()),
        SslMode::VerifyCa {
            root_cert: Some(other.certificate.clone()),
        },
        SslMode::VerifyFull { root_cert: None },
    ] {
        let result = open(&config, mode).await;
        assert_refused(result, "certificate is not trusted");
    }
    assert_eq!(received.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_name_is_checked_by_verify_full_alone() {
    let identity = identity("name", 2);
    let Some((mut config, received)) = tls_server(&identity).await else {
        return;
    };
    config.host = "db.invalid".into();
    let result = open(&config, verify_full(identity.certificate.clone())).await;
    assert_refused(result, "not for the host name `db.invalid`");
    assert_eq!(received.load(Ordering::SeqCst), 0);
    let mode = SslMode::VerifyCa {
        root_cert: Some(identity.certificate.clone()),
    };
    assert_answers(open(&config, mode).await.expect("connects")).await;
}

#[tokio::test]
async fn an_expired_certificate_is_refused() {
    let identity = Identity::expired(folder(), "redis-expired").await;
    let Some((config, _)) = tls_server(&identity).await else {
        return;
    };
    let result = open(&config, verify_full(identity.certificate.clone())).await;
    assert_refused(result, "certificate expired");
}

#[tokio::test]
async fn the_trusted_certificate_is_the_only_one_accepted() {
    let expired = Identity::expired(folder(), "redis-pinned").await;
    let other = identity("not-pinned", 2);
    let Some((mut config, received)) = tls_server(&expired).await else {
        return;
    };
    config.host = "db.invalid".into();
    let mode = SslMode::VerifyFull { root_cert: None };
    let refused = open(&config, mode.clone()).await.expect_err("a refusal");
    let offered = refused.refused_certificate.expect("it can be trusted");

    config.trusted_certificate = Some(other.pem());
    for mode in [mode.clone(), SslMode::Require] {
        let err = open(&config, mode).await.expect_err("a refusal");
        assert!(err.message.contains(&offered.fingerprint), "{err}");
        assert!(err.message.contains("not the one trusted"), "{err}");
        assert_eq!(err.refused_certificate, None);
    }
    assert_eq!(received.load(Ordering::SeqCst), 0);

    config.trusted_certificate = Some(offered.pem);
    assert_answers(open(&config, mode).await.expect("connects")).await;
}

#[tokio::test]
async fn a_server_without_tls_is_refused() {
    let Some(mut config) = test_server() else {
        return;
    };
    config
        .properties
        .push(("connect_timeout".into(), "2".into()));
    let result = open(&config, SslMode::Require).await;
    assert_refused(result, "support TLS");
}

/// A stand-in for a server without TLS that answers what it cannot read.
#[tokio::test]
async fn the_password_is_not_sent_to_a_server_without_tls() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address: SocketAddr = listener.local_addr().expect("its address");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a client");
        let mut received = vec![0; 4096];
        let read = socket.read(&mut received).await.expect("a hello");
        received.truncate(read);
        let reply = b"-ERR unknown command\r\n";
        socket.write_all(reply).await.expect("replies");
        socket.read_to_end(&mut received).await.ok();
        received
    });
    let config = ConnectionConfig {
        name: "test".into(),
        engine: df_driver_api::Engine::Redis,
        host: "127.0.0.1".into(),
        host_addr: None,
        port: address.port(),
        database: String::new(),
        user: Some("ann".into()),
        read_only: false,
        ssl_mode: SslMode::Require,
        properties: Vec::new(),
        trusted_certificate: None,
    };

    let result = connect(&config, Some("not-to-be-seen")).await;

    assert_refused(result, "the server does not support TLS");
    let received = server.await.expect("the server");
    let seen = received
        .windows(14)
        .any(|window| window == b"not-to-be-seen");
    assert!(!seen);
}

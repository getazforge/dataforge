//! TLS against the server of `DF_TEST_REDIS_PORT`, behind a front of the test's own that
//! speaks TLS to the driver with a certificate made for the run by `openssl`.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, Session as _, SslMode};
use df_driver_redis::{RedisSession, connect};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::support::test_server;

/// A self-signed certificate for `localhost`, and its key.
struct Identity {
    certificate: PathBuf,
    key: PathBuf,
}

/// Valid for `days`; one of no days expires as it is made.
fn identity(name: &str, days: u32) -> Identity {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = |extension: &str| folder.join(format!("redis-{name}.{extension}"));
    let (certificate, key, request) = (file("crt"), file("key"), file("csr"));
    run(openssl(&[
        "req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -batch",
        "-subj /CN=localhost -addext subjectAltName=DNS:localhost",
    ])
    .arg("-keyout")
    .arg(&key)
    .arg("-out")
    .arg(&request));
    // `req -x509` takes no validity of zero days; `x509` does.
    run(
        openssl(&["x509 -req -copy_extensions copy -days", &days.to_string()])
            .arg("-in")
            .arg(&request)
            .arg("-signkey")
            .arg(&key)
            .arg("-out")
            .arg(&certificate),
    );
    Identity { certificate, key }
}

fn openssl(options: &[&str]) -> Command {
    let mut command = Command::new("openssl");
    command.args(options.iter().flat_map(|words| words.split(' ')));
    command
}

fn run(command: &mut Command) {
    let output = command.output().expect("runs openssl");
    assert!(output.status.success(), "{output:?}");
}

/// A TLS server that hands what it decrypts to `upstream`. `received` counts the bytes
/// the client sent after the handshake.
async fn front(identity: &Identity, upstream: String) -> (u16, Arc<AtomicUsize>) {
    let certificate = CertificateDer::from_pem_file(&identity.certificate).expect("a certificate");
    let key = PrivateKeyDer::from_pem_file(&identity.key).expect("a key");
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .expect("a server");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("its address").port();
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (acceptor, upstream, count) = (acceptor.clone(), upstream.clone(), count.clone());
            tokio::spawn(async move {
                let Ok(client) = acceptor.accept(socket).await else {
                    return;
                };
                let server = TcpStream::connect(upstream).await.expect("the server");
                let (mut from_client, mut to_client) = tokio::io::split(client);
                let (mut from_server, mut to_server) = server.into_split();
                tokio::spawn(
                    async move { tokio::io::copy(&mut from_server, &mut to_client).await },
                );
                let mut buffer = [0; 4096];
                while let Ok(read @ 1..) = from_client.read(&mut buffer).await {
                    count.fetch_add(read, Ordering::SeqCst);
                    if to_server.write_all(&buffer[..read]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (port, received)
}

/// A front of the test server; `None` skips the test.
async fn tls_server(identity: &Identity) -> Option<(ConnectionConfig, Arc<AtomicUsize>)> {
    let mut config = test_server()?;
    let (port, received) = front(identity, format!("{}:{}", config.host, config.port)).await;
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
            root_cert: Some(other.certificate),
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
        root_cert: Some(identity.certificate),
    };
    assert_answers(open(&config, mode).await.expect("connects")).await;
}

#[tokio::test]
async fn an_expired_certificate_is_refused() {
    let identity = identity("expired", 0);
    let Some((config, _)) = tls_server(&identity).await else {
        return;
    };
    // Certificates count time in whole seconds.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let result = open(&config, verify_full(identity.certificate)).await;
    assert_refused(result, "certificate expired");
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
    };

    let result = connect(&config, Some("not-to-be-seen")).await;

    assert_refused(result, "the server does not support TLS");
    let received = server.await.expect("the server");
    let seen = received
        .windows(14)
        .any(|window| window == b"not-to-be-seen");
    assert!(!seen);
}

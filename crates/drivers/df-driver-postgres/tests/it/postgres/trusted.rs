//! A certificate trusted for one source, over a TLS server made for the run in front of the
//! test server. They run when `DF_TEST_PG_PORT` is set; the variables are those of
//! `driver.rs`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use df_driver_api::{ConnectionConfig, DriverError, ErrorKind, SslMode};
use df_driver_postgres::connect;
use df_test_tls::{Identity, Protocol, front};

use super::tls::{assert_cancels, config, var};

fn identity(name: &str) -> Identity {
    Identity::new(Path::new(env!("CARGO_TARGET_TMPDIR")), name, 2)
}

/// A server with `identity`, and a count of the bytes it was sent after the handshake.
/// `None`, with the test skipped, when there is no test server.
async fn server(identity: &Identity) -> Option<(ConnectionConfig, Arc<AtomicUsize>)> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let upstream = format!("{}:{port}", var("DF_TEST_PG_HOST", "127.0.0.1"));
    let (port, received) = front(identity, Protocol::Postgres, upstream).await;
    let config = ConnectionConfig {
        host: "127.0.0.1".into(),
        ..config(port, SslMode::VerifyFull { root_cert: None })
    };
    Some((config, received))
}

async fn refusal(config: &ConnectionConfig) -> DriverError {
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let err = connect(config, Some(&password)).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection);
    err
}

#[tokio::test]
async fn the_trusted_certificate_is_the_only_one_accepted() {
    let (identity, other) = (self::identity("pg-trusted"), self::identity("pg-other"));
    let Some((mut config, received)) = server(&identity).await else {
        return;
    };
    let offered = refusal(&config).await.refused_certificate;
    let offered = offered.expect("it can be trusted");

    config.trusted_certificate = Some(other.pem());
    let trusted = df_driver_tls::fingerprint(&other.pem()).expect("a certificate");
    for mode in [config.ssl_mode.clone(), SslMode::Require] {
        config.ssl_mode = mode;
        let err = refusal(&config).await;
        assert!(err.message.contains(&offered.fingerprint), "{err}");
        assert!(err.message.contains(&trusted), "{err}");
        assert_eq!(err.refused_certificate, None);
    }
    assert_eq!(received.load(Ordering::SeqCst), 0);

    config.ssl_mode = SslMode::VerifyFull { root_cert: None };
    config.trusted_certificate = Some(offered.pem);
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect(&config, Some(&password)).await.expect("connects");
    // The cancel request opens its own connection, held to the same certificate.
    assert_cancels(session).await;
}

#[tokio::test]
async fn the_trusted_certificate_without_its_key_is_refused() {
    let (identity, other) = (self::identity("pg-copied"), self::identity("pg-copier"));
    std::fs::copy(&other.key, &identity.key).expect("copies the key");
    let Some((mut config, received)) = server(&identity).await else {
        return;
    };
    config.trusted_certificate = Some(identity.pem());
    assert_eq!(refusal(&config).await.refused_certificate, None);
    assert_eq!(received.load(Ordering::SeqCst), 0);
}

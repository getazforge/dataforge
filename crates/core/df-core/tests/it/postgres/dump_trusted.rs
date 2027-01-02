//! A server whose certificate the data source trusts, behind a TLS front with one made for
//! the run. Needs `pg_dump` and `openssl` on `PATH` and the server of `DF_TEST_PG_PORT`, as
//! the direct dumps of [`super::dump_tunnel`]; skipped otherwise.

use std::net::Ipv4Addr;
use std::path::Path;

use df_core::dump::{self, DumpFormat, DumpOptions};
use df_core::{ConnectionProfile, CoreError, open_session};
use df_driver_api::{Engine, ErrorKind, SslMode};
use df_test_tls::{Identity, Protocol, front};
use forge_secrets::MemoryStore;

use super::dump_tunnel::profile;

/// The profile of the test server through a front that presents `identity`, which it does
/// not trust yet.
async fn behind(identity: &Identity) -> Option<(ConnectionProfile, MemoryStore)> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let (mut profile, secrets) = profile(None, Path::new(""));
    let config = &mut profile.config;
    let upstream = format!("{}:{port}", config.host);
    (config.port, _) = front(identity, Protocol::Postgres, upstream).await;
    config.host = "localhost".to_owned();
    config.host_addr = Some(Ipv4Addr::LOCALHOST.into());
    config.ssl_mode = SslMode::VerifyFull { root_cert: None };
    Some((profile, secrets))
}

/// Connects, trusts the certificate that is refused, and connects again.
async fn trust(profile: &mut ConnectionProfile, secrets: &MemoryStore) {
    let refused = open_session(profile, secrets).await.map(drop);
    let refused = refused.expect_err("the system does not know it");
    let error = refused.driver_error().expect("the driver's");
    let certificate = error.refused_certificate.as_ref().expect("it is offered");
    profile.config.trusted_certificate = Some(certificate.pem.clone());
    let connected = open_session(profile, secrets).await.map(drop);
    connected.expect("the certificate is trusted");
}

#[tokio::test]
async fn pg_dump_takes_the_trusted_certificate_as_its_ca_file() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let server = Identity::new(folder, "dump-trusted", 2);
    let Some((mut profile, secrets)) = behind(&server).await else {
        return;
    };
    let file = folder.join(format!("dump-trusted-{}.sql", std::process::id()));
    // No test changes this schema; a dump of them all fails when another test drops a table.
    let options = DumpOptions::new(DumpFormat::Plain, "sales", &file);
    trust(&mut profile, &secrets).await;
    for mode in [
        SslMode::VerifyFull { root_cert: None },
        SslMode::VerifyCa { root_cert: None },
        SslMode::Require,
    ] {
        profile.config.ssl_mode = mode;
        let run = dump::dump(&profile, &secrets, &options, &mut |_| {}).await;
        run.expect("libpq accepts it");
        let script = std::fs::read_to_string(&file).expect("the dump");
        assert!(script.contains("CREATE TABLE sales.orders"));
        assert!(script.contains("PostgreSQL database dump complete"));
        std::fs::remove_file(&file).expect("removable");
    }

    let other = Identity::new(folder, "dump-not-trusted", 2);
    profile.config.trusted_certificate = Some(other.pem());
    for mode in [SslMode::VerifyFull { root_cert: None }, SslMode::Require] {
        profile.config.ssl_mode = mode;
        assert_refused(&profile, &secrets, &options).await;
    }
}

#[tokio::test]
async fn pg_dump_refuses_an_expired_certificate_that_is_trusted() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let server = Identity::expired(folder, "dump-expired").await;
    let Some((mut profile, secrets)) = behind(&server).await else {
        return;
    };
    trust(&mut profile, &secrets).await;
    let file = folder.join(format!("dump-expired-{}.sql", std::process::id()));
    let options = DumpOptions::new(DumpFormat::Plain, "public", &file);
    assert_refused(&profile, &secrets, &options).await;
}

async fn assert_refused(profile: &ConnectionProfile, secrets: &MemoryStore, options: &DumpOptions) {
    let refused = dump::dump(profile, secrets, options, &mut |_| {}).await;
    let Err(CoreError::ToolFailed(run)) = refused else {
        panic!("expected a refusal, got {refused:?}");
    };
    assert!(run.refused_trusted, "{run}");
    assert!(run.to_string().contains("only when it is self-signed"));
    assert!(!options.file.exists());
}

#[tokio::test]
async fn an_engine_that_cannot_check_it_refuses_a_trusted_certificate() {
    let (mut profile, secrets) = profile(None, Path::new(""));
    profile.config.trusted_certificate = Some("PEM".to_owned());
    for engine in [Engine::SqlServer, Engine::MongoDb, Engine::MySql] {
        profile.config.engine = engine;
        let refused = open_session(&profile, &secrets).await.map(drop);
        let refused = refused.expect_err("nothing is opened");
        let kind = refused.driver_error().map(|error| error.kind);
        assert_eq!(kind, Some(ErrorKind::Unsupported), "{engine}");
    }
}

//! Session naming, server information and closing from outside, against a real server.
//! Runs when `DF_TEST_PG_PORT` is set; see `postgres.rs` for the variables.

use std::time::{Duration, Instant};

use df_driver_api::{
    ConnectionConfig, DriverError, Engine, ErrorKind, ExecOutcome, Session, SslMode,
};
use df_driver_postgres::{PgSession, connect_as};

fn config() -> Option<ConnectionConfig> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    Some(ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    })
}

async fn open(
    config: &ConnectionConfig,
    application_name: Option<&str>,
) -> Result<PgSession, DriverError> {
    let password = std::env::var("DF_TEST_PG_PASSWORD").unwrap_or_else(|_| "postgres".to_owned());
    connect_as(config, Some(&password), application_name).await
}

async fn session(application_name: Option<&str>) -> Option<PgSession> {
    let session = open(&config()?, application_name).await;
    Some(session.expect("connects"))
}

fn properties(given: &[(&str, &str)]) -> Vec<(String, String)> {
    given
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

async fn value(session: &mut PgSession, sql: &str) -> String {
    match session.execute(sql, 1).await.expect("runs") {
        ExecOutcome::Rows(set) => set.rows[0][0].clone().expect("a value"),
        ExecOutcome::Command { .. } => panic!("expected rows"),
    }
}

/// Waits for the server to end the backends of `application_name`.
async fn assert_ends(observer: &mut PgSession, application_name: &str) {
    let count = format!(
        "select count(*) from pg_stat_activity where application_name = '{application_name}'"
    );
    let started = Instant::now();
    while value(observer, &count).await != "0" {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "still connected"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn names_the_session_and_defaults_to_dataforge() {
    let name = "current_setting('application_name')";
    let Some(mut named) = session(Some("df-test-name")).await else {
        return;
    };
    let mut unnamed = session(None).await.expect("configured");
    assert_eq!(
        value(&mut named, &format!("select {name}")).await,
        "df-test-name"
    );
    assert_eq!(
        value(&mut unnamed, &format!("select {name}")).await,
        "DataForge"
    );
}

#[tokio::test]
async fn a_session_starts_with_its_properties_and_keeps_them() {
    let Some(mut config) = config() else {
        return;
    };
    config.read_only = true;
    config.properties = properties(&[
        ("connect_timeout", "5"),
        ("keepalives_idle", "60"),
        ("statement_timeout", "4000"),
        // The space must not start an option of its own.
        ("search_path", r#""a -c b\c", public"#),
        ("timezone", "Asia/Tokyo"),
    ]);
    let mut s = open(&config, None).await.expect("connects");
    for reset in [false, true] {
        if reset {
            s.execute("reset all", 1).await.expect("runs");
        }
        for (name, held) in [
            ("statement_timeout", "4s"),
            ("search_path", r#""a -c b\c", public"#),
            ("timezone", "Asia/Tokyo"),
            ("default_transaction_read_only", "on"),
        ] {
            assert_eq!(value(&mut s, &format!("show {name}")).await, held);
        }
    }
}

#[tokio::test]
async fn a_property_it_cannot_hold_to_is_refused_before_connecting() {
    let Some(mut config) = config() else {
        return;
    };
    // Nothing listens there: an attempt would be a connection error.
    config.port = 1;
    for (name, value) in [
        ("statment_timeout", "4000"),
        ("statement_timeout", "soon"),
        ("sslmode", "disable"),
        ("options", "-c ssl=off"),
    ] {
        config.properties = properties(&[(name, value)]);
        let Err(refused) = open(&config, None).await else {
            panic!("{name} was taken");
        };
        assert_eq!(refused.kind, ErrorKind::Unsupported, "{name}");
        assert!(refused.message.contains(name), "{}", refused.message);
    }
}

#[tokio::test]
async fn reports_the_server_product_and_version() {
    let Some(mut s) = session(None).await else {
        return;
    };
    let version = value(&mut s, "show server_version").await;
    let info = s.server_info().await.expect("reads");
    assert_eq!(
        (info.product.as_str(), info.version),
        ("PostgreSQL", version)
    );
}

#[tokio::test]
async fn closing_an_idle_session_ends_it_on_the_server() {
    let Some(mut s) = session(Some("df-test-idle")).await else {
        return;
    };
    let mut observer = session(None).await.expect("configured");
    s.execute("begin", 0).await.expect("begins");
    let closer = s.closer();
    assert!(!closer.is_closed());

    closer.close().await;

    assert!(closer.is_closed());
    let err = s.execute("select 1", 1).await.expect_err("closed");
    assert_eq!(err.kind, ErrorKind::Connection);
    assert_ends(&mut observer, "df-test-idle").await;
}

#[tokio::test]
async fn closing_a_busy_session_stops_its_statement() {
    let Some(mut s) = session(Some("df-test-busy")).await else {
        return;
    };
    let mut observer = session(None).await.expect("configured");
    let closer = s.closer();
    let running = tokio::spawn(async move { s.execute("select pg_sleep(30)", 1).await });
    tokio::time::sleep(Duration::from_millis(300)).await;

    closer.close().await;

    assert!(running.await.expect("joins").is_err());
    assert_ends(&mut observer, "df-test-busy").await;
}

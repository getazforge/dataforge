//! Session naming, server information and closing from outside, against a real server.
//! Runs when `DF_TEST_PG_PORT` is set; see `postgres.rs` for the variables.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::{Duration, Instant};

use df_driver_api::{ConnectionConfig, Engine, ErrorKind, ExecOutcome, Session, SslMode};
use df_driver_postgres::{PgSession, connect_as};

async fn session(application_name: Option<&str>) -> Option<PgSession> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect_as(&config, Some(&password), application_name).await;
    Some(session.expect("connects"))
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

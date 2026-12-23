//! How a schema listing places partitions, against a real server. Runs when
//! `DF_TEST_PG_PORT` is set; see `postgres.rs` for the variables.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use df_driver_api::{ConnectionConfig, Engine, Session, SslMode, TableEntry};
use df_driver_postgres::{PgSession, connect};

async fn session() -> Option<PgSession> {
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
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

async fn run(session: &mut PgSession, statement: &str) {
    session.execute(statement, 1).await.expect("runs");
}

fn partitioned(name: &str, partitions: &[&str]) -> TableEntry {
    TableEntry {
        name: name.to_owned(),
        partitions: partitions.iter().map(|&p| p.to_owned()).collect(),
        partitioned: true,
    }
}

fn plain(name: &str) -> TableEntry {
    TableEntry {
        name: name.to_owned(),
        ..TableEntry::default()
    }
}

/// The tree crosses from `{a}` to `{b}` and back: `events` > `{b}.mid` > `{a}.back`.
#[tokio::test]
async fn lists_each_partition_once_under_its_top_table_of_the_same_schema() {
    let Some(mut s) = session().await else { return };
    let [a, b] = ["a", "b"].map(|n| format!("df_it_list_{n}_{}", std::process::id()));
    let drop = format!("drop schema if exists {a}, {b} cascade");
    run(&mut s, &drop).await;
    for statement in [
        "create schema {a}",
        "create schema {b}",
        "create table {a}.events (n int) partition by range (n)",
        "create table {a}.y2025 partition of {a}.events for values from (0) to (10) \
         partition by range (n)",
        // Sorts before its parent and its top table.
        "create table {a}.a_q2 partition of {a}.y2025 for values from (5) to (10)",
        "create table {a}.y2025_q1 partition of {a}.y2025 for values from (0) to (5)",
        "create table {a}.y2026 partition of {a}.events for values from (10) to (20)",
        "create table {b}.far partition of {a}.events for values from (20) to (30)",
        "create table {b}.mid partition of {a}.events for values from (30) to (50) \
         partition by range (n)",
        "create table {b}.mid_local partition of {b}.mid for values from (30) to (40)",
        "create table {a}.back partition of {b}.mid for values from (40) to (50) \
         partition by range (n)",
        "create table {a}.back_leaf partition of {a}.back for values from (40) to (50)",
    ] {
        run(&mut s, &statement.replace("{a}", &a).replace("{b}", &b)).await;
    }

    let in_a = s.list_schema(&a).await.unwrap().tables;
    let in_b = s.list_schema(&b).await.unwrap().tables;
    run(&mut s, &drop).await;

    assert_eq!(
        in_a,
        [
            partitioned("back", &["back_leaf"]),
            partitioned("events", &["a_q2", "y2025", "y2025_q1", "y2026"]),
        ]
    );
    assert_eq!(in_b, [plain("far"), partitioned("mid", &["mid_local"])]);
}

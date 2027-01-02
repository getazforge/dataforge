//! Scripts of partitioned tables run against a real server. Runs when `DF_TEST_PG_PORT` is
//! set; see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables. The `sales` test
//! needs the conformance seed data.

use df_core::{schema_ddl, table_ddl};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode};
use df_driver_postgres::{PgSession, connect};

use crate::guard::DropGuard;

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
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

async fn run(session: &mut PgSession, sql: &str) {
    session
        .execute(sql, 1)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"));
}

/// Runs the script of the schema `from` with every name of `from` moved to `to`.
async fn copy_schema(session: &mut PgSession, from: &str, to: &str) -> String {
    let script = schema_ddl(Engine::Postgres, session, from)
        .await
        .expect("scripts");
    let moved = script
        .replace(
            &format!("schema if not exists {from};"),
            &format!("schema if not exists {to};"),
        )
        .replace(&format!("{from}."), &format!("{to}."));
    for statement in df_sql::split(&moved) {
        run(session, statement.text).await;
    }
    script
}

/// The definition of `from.name` and of its copy, written as if both were in `to`. How an
/// identity is numbered is left out: a script makes one of a serial column, which has none.
async fn definitions(
    session: &mut PgSession,
    (from, to): (&str, &str),
    name: &str,
) -> (String, String) {
    let mut original = session.table_definition(from, name).await.unwrap().unwrap();
    let mut copy = session.table_definition(to, name).await.unwrap().unwrap();
    for column in original.columns.iter_mut().chain(&mut copy.columns) {
        column.identity = None;
    }
    (
        format!("{original:?}").replace(from, to),
        format!("{copy:?}"),
    )
}

#[tokio::test]
async fn the_sales_script_creates_payments_with_its_partitions_again() {
    let Some(mut s) = session().await else { return };
    let to = format!("df_it_part_sales_{}", std::process::id());
    let _guard = DropGuard::schema(&to);
    run(&mut s, &format!("drop schema if exists {to} cascade")).await;

    let script = copy_schema(&mut s, "sales", &to).await;
    let names = ["payments", "payments_2025", "payments_2026"];
    let mut copies = Vec::new();
    for name in names {
        copies.push(definitions(&mut s, ("sales", &to), name).await);
    }
    let root = s.table_definition(&to, "payments").await.unwrap().unwrap();

    for (original, copy) in copies {
        assert_eq!(copy, original, "{script}");
    }
    assert_eq!(root.partition_key.as_deref(), Some("RANGE (paid_at)"));
    let partitions: Vec<&str> = root.partitions.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(partitions, names[1..]);
    assert!(!script.contains("-- not included"), "{script}");
}

#[tokio::test]
async fn a_script_recreates_what_each_partition_adds() {
    let Some(mut s) = session().await else { return };
    let from = format!("df_it_part_{}", std::process::id());
    let to = format!("{from}_copy");
    let _guards = [&from, &to].map(|name| DropGuard::schema(name));
    run(
        &mut s,
        &format!("drop schema if exists {from}, {to} cascade"),
    )
    .await;
    for ddl in [
        "create schema {s}",
        "create table {s}.kinds (id int primary key)",
        "create table {s}.events (id bigserial, at int not null, kind int not null, note text, \
         twice int generated always as (at * 2) stored, primary key (id, at, kind), \
         constraint positive check (at > 0), foreign key (kind) references {s}.kinds) \
         partition by range (at)",
        "create index events_note on {s}.events (note)",
        "comment on table {s}.events is 'things'",
        "create table {s}.events_1 partition of {s}.events \
         (note with options default 'first' not null, constraint small check (at < 10)) \
         for values from (1) to (10)",
        "comment on table {s}.events_1 is 'the first'",
        "comment on column {s}.events_1.kind is 'its kind'",
        "create index events_1_own on {s}.events_1 (kind) where kind > 0",
        "create table {s}.events_2 partition of {s}.events for values from (10) to (20) \
         partition by list (kind)",
        "create table {s}.events_2a partition of {s}.events_2 for values in (1, 2)",
        "create table {s}.events_2z partition of {s}.events_2 default",
        "create table {s}.events_other partition of {s}.events default",
        // Both keys point into the tree, one of them at a single partition.
        "create unique index events_1_at on {s}.events_1 (at)",
        "create table {s}.a_log (event bigint, at int, kind int, first int, \
         foreign key (event, at, kind) references {s}.events, \
         foreign key (first) references {s}.events_1 (at))",
        "create view {s}.over_events as select id, at from {s}.events",
        "create view {s}.over_partition as select id from {s}.events_2a",
    ] {
        run(&mut s, &ddl.replace("{s}", &from)).await;
    }

    let script = copy_schema(&mut s, &from, &to).await;
    let mut copies = Vec::new();
    for name in [
        "a_log",
        "events",
        "events_1",
        "events_2",
        "events_2a",
        "events_2z",
        "events_other",
    ] {
        copies.push(definitions(&mut s, (&from, &to), name).await);
    }
    let views = [
        s.describe_view(&to, "over_events").await.unwrap(),
        s.describe_view(&to, "over_partition").await.unwrap(),
    ];
    let first = s.table_definition(&to, "events_1").await.unwrap().unwrap();
    run(&mut s, &format!("drop schema {to} cascade")).await;
    // The script of the one table, copied next to the tables it points to.
    run(&mut s, &format!("create schema {to}")).await;
    let one = table_ddl(Engine::Postgres, &mut s, &from, "events", &to)
        .await
        .expect("scripts");
    for statement in df_sql::split(&one) {
        run(&mut s, statement.text).await;
    }
    let copied = s.table_definition(&to, "events").await.unwrap().unwrap();

    for (original, copy) in copies {
        assert_eq!(copy, original, "{script}");
    }
    for view in views {
        assert!(view.is_some(), "{script}");
    }
    let constraints: Vec<&str> = first.constraints.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(constraints, ["small"]);
    let indexes: Vec<&str> = first.indexes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(indexes, ["events_1_at", "events_1_own"]);
    let columns: Vec<&str> = first.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(columns, ["kind", "note"]);
    assert_eq!(copied.partitions.len(), 3, "{one}");
}

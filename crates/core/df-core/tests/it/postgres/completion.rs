//! Completion after a schema's name against a real server. Runs when `DF_TEST_PG_PORT`
//! is set; see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use df_core::Explorer;
use df_core::completion::{Suggestion, SuggestionKind, complete};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode};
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
        properties: Vec::new(),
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

/// Completes at the end of `text`.
async fn at_end(explorer: &mut Explorer, text: &str) -> Vec<Suggestion> {
    complete(Engine::Postgres, text, text.len(), None, explorer)
        .await
        .expect("completes")
}

fn suggestion(name: &str, kind: SuggestionKind, insert: &str) -> Suggestion {
    Suggestion {
        name: name.to_owned(),
        kind,
        insert: insert.to_owned(),
    }
}

#[tokio::test]
async fn a_schemas_name_and_a_dot_offer_its_tables_and_views() {
    let Some(mut s) = session().await else { return };
    let plain = format!("df_it_completion_{}", std::process::id());
    let mixed = format!("Df It Completion {}", std::process::id());
    let drop = format!("drop schema if exists {plain}, \"{mixed}\" cascade");
    run(&mut s, &drop).await;
    for ddl in [
        format!("create schema {plain}"),
        format!("create materialized view {plain}.a_snapshot as select 1 as a"),
        format!("create view {plain}.b_view as select 1 as a"),
        format!("create table {plain}.c_table (a int)"),
        format!("create schema \"{mixed}\""),
        format!("create table \"{mixed}\".\"Order Lines\" (a int)"),
    ] {
        run(&mut s, &ddl).await;
    }
    let session = session().await.expect("the port is still set");
    let mut explorer = Explorer::new(Box::new(session));

    let expected = [
        suggestion("c_table", SuggestionKind::Table, "c_table"),
        suggestion("b_view", SuggestionKind::View, "b_view"),
        suggestion("a_snapshot", SuggestionKind::MaterializedView, "a_snapshot"),
    ];
    let upper = plain.to_uppercase();
    for text in [
        format!("select * from {plain}."),
        format!("select * from {upper}."),
        format!("select * from pg_catalog.pg_class join {plain}."),
        format!("select {plain}."),
    ] {
        assert_eq!(at_end(&mut explorer, &text).await, expected, "{text}");
    }

    let quoted = format!("select * from \"{mixed}\".");
    let lines = suggestion("Order Lines", SuggestionKind::Table, "\"Order Lines\"");
    assert_eq!(at_end(&mut explorer, &quoted).await, [lines]);

    // The wrong case in quotes names no schema, and system schemas are hidden.
    for text in [format!("select \"{upper}\"."), "select pg_catalog.".into()] {
        assert_eq!(at_end(&mut explorer, &text).await, [], "{text}");
    }

    run(&mut s, &drop).await;
}

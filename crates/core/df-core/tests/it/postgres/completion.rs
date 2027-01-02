//! Completion after a schema's name against a real server. Runs when `DF_TEST_PG_PORT`
//! is set; see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use df_core::Explorer;
use df_core::completion::{Suggestion, SuggestionKind, complete};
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
    let _guards = [&plain, &mixed].map(|name| DropGuard::schema(name));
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
}

#[tokio::test]
async fn a_queries_columns_are_offered_without_a_dot() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_columns_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    for ddl in [
        format!("create schema {schema}"),
        format!("create table {schema}.orders (id int, \"Total Due\" int)"),
        format!("create table {schema}.customers (id int, name text)"),
    ] {
        run(&mut s, &ddl).await;
    }
    let session = session().await.expect("the port is still set");
    let mut explorer = Explorer::new(Box::new(session));
    let both = format!("from {schema}.orders o join customers c on true");
    let joined = "o.id \"Total Due\" c.id name";
    // `|` marks the caret.
    let cases = [
        (format!("select | {both}"), joined),
        (format!("select * {both} where |"), joined),
        (format!("select * {both} group by name order by |"), joined),
        // Before `from` there is no table yet.
        ("select |".to_owned(), ""),
        (
            format!("select (select | from customers) {both}"),
            "id name",
        ),
        // A CTE takes the name, and its columns are not the table's.
        (
            "with orders as (select 1) select | from orders".to_owned(),
            "",
        ),
        (
            "with t as (select | from orders) select 1".to_owned(),
            "id \"Total Due\"",
        ),
        // The same name in one table twice.
        (
            "select | from customers, customers c2".to_owned(),
            "customers.id customers.name c2.id c2.name",
        ),
    ];
    for (marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let text = marked.replacen('|', "", 1);
        let offered = complete(Engine::Postgres, &text, caret, Some(&schema), &mut explorer)
            .await
            .expect("completes");
        let columns = offered
            .iter()
            .filter(|s| matches!(s.kind, SuggestionKind::Column { .. }));
        let inserts: Vec<&str> = columns.map(|s| s.insert.as_str()).collect();
        assert_eq!(inserts.join(" "), expected, "{marked}");
    }
}

#[tokio::test]
async fn writes_and_calls_are_offered_their_names() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_writes_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    for ddl in [
        format!("create schema {schema}"),
        format!("create table {schema}.orders (id int, \"Total Due\" int)"),
        format!("create view {schema}.paid as select id from {schema}.orders"),
        format!("create function {schema}.total(a int) returns int language sql as 'select a'"),
        format!("create function {schema}.total(a text) returns text language sql as 'select a'"),
        format!("create procedure {schema}.close() language sql as 'select 1'"),
    ] {
        run(&mut s, &ddl).await;
    }
    let session = session().await.expect("the port is still set");
    let mut explorer = Explorer::new(Box::new(session));
    let table = format!("{schema}.orders");
    let (view, function) = (format!("{schema}.paid"), format!("{schema}.total("));
    let procedure = format!("{schema}.close(");
    // Each case is a text and what is offered first, which is the current schema's.
    let cases = [
        ("insert into ".to_owned(), vec![&*table, &*view]),
        ("update ".to_owned(), vec![&*table, &*view]),
        ("delete from ".to_owned(), vec![&*table, &*view]),
        ("merge into ".to_owned(), vec![&*table, &*view]),
        ("truncate ".to_owned(), vec![&*table]),
        ("select * from ".to_owned(), vec![&*table]),
        ("select ".to_owned(), vec![&*function]),
        (
            format!("insert into {schema}.orders ("),
            vec!["id", "\"Total Due\""],
        ),
        ("insert into paid (".to_owned(), vec!["id"]),
        ("call ".to_owned(), vec![&*procedure]),
        (format!("call {schema}."), vec!["close("]),
        (
            format!("select {schema}."),
            vec!["orders", "paid", "total("],
        ),
    ];
    for (text, expected) in cases {
        let offered = complete(
            Engine::Postgres,
            &text,
            text.len(),
            Some(&schema),
            &mut explorer,
        )
        .await
        .expect("completes");
        let first: Vec<&str> = offered
            .iter()
            .take(expected.len())
            .map(|s| s.insert.as_str())
            .collect();
        assert_eq!(first, expected, "{text}");
    }
}

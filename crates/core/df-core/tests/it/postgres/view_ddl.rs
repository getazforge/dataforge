//! View scripts run against a real server. Runs when `DF_TEST_PG_PORT` is set; see
//! `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use df_core::{CoreError, QueryTab, ScriptMode, TxMode, schema_ddl, view_ddl};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode, ViewDefinition};
use df_driver_postgres::{PgSession, connect};

use crate::guard::DropGuard;

pub(super) fn config() -> Option<(ConnectionConfig, String)> {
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
    Some((config, var("DF_TEST_PG_PASSWORD", "postgres")))
}

pub(super) async fn session() -> Option<PgSession> {
    let (config, password) = config()?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

pub(super) async fn run(session: &mut PgSession, sql: &str) {
    session
        .execute(sql, 1)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"));
}

/// Scripts `from.name`, creates it again as `to.name` from that script and returns both
/// definitions. Only the object's own name moves: its query still reads `from`.
async fn recreate(
    session: &mut PgSession,
    (from, to): (&str, &str),
    name: &str,
) -> (ViewDefinition, ViewDefinition) {
    let script = view_ddl(Engine::Postgres, session, from, name)
        .await
        .expect("scripts");
    let moved = script.replace(&format!("{from}.{name}"), &format!("{to}.{name}"));
    for statement in df_sql::split(&moved) {
        run(session, statement.text).await;
    }
    let original = session.describe_view(from, name).await.unwrap().unwrap();
    let copy = session.describe_view(to, name).await.unwrap().unwrap();
    (original, copy)
}

#[tokio::test]
async fn a_view_script_creates_the_same_view_again() {
    let Some(mut s) = session().await else { return };
    let from = format!("df_it_view_{}", std::process::id());
    let to = format!("{from}_copy");
    let _guards = [&from, &to].map(|name| DropGuard::schema(name));
    run(
        &mut s,
        &format!("drop schema if exists {from}, {to} cascade"),
    )
    .await;
    for ddl in [
        "create schema {from}",
        "create schema {to}",
        "create table {from}.t (a int, b text)",
        "create view {from}.v with (security_barrier=true) as \
         select a, b as label from {from}.t where a > 0",
        "comment on view {from}.v is 'the user''s; view'",
        "create materialized view {from}.m with (fillfactor=70) as select a, b from {from}.t",
        "comment on materialized view {from}.m is 'kept'",
        "create unique index m_a on {from}.m (a)",
        "create index \"By B\" on {from}.m (lower(b)) where a > 0",
    ] {
        run(&mut s, &ddl.replace("{from}", &from).replace("{to}", &to)).await;
    }

    let (view, view_copy) = recreate(&mut s, (&from, &to), "v").await;
    let (materialized, materialized_copy) = recreate(&mut s, (&from, &to), "m").await;
    let indexes = s.table_definition(&to, "m").await.unwrap().unwrap().indexes;
    let table = view_ddl(Engine::Postgres, &mut s, &from, "t").await;

    for (original, copy) in [(view, view_copy), (materialized, materialized_copy)] {
        let expected = ViewDefinition {
            schema: to.clone(),
            ..original
        };
        assert_eq!(copy, expected);
    }
    let names: Vec<(&str, bool)> = indexes
        .iter()
        .map(|i| (i.name.as_str(), i.unique))
        .collect();
    assert_eq!(names, [("By B", false), ("m_a", true)]);
    assert!(
        matches!(table, Err(CoreError::ObjectNotFound(_))),
        "{table:?}"
    );
}

#[tokio::test]
async fn a_schema_script_creates_its_sequences_comments_and_views_on_an_empty_database() {
    let Some((mut config, password)) = config() else {
        return;
    };
    let mut s = connect(&config, Some(&password)).await.expect("connects");
    let schema = format!("df_it_schema_views_{}", std::process::id());
    let database = format!("{schema}_copy");
    let _guard = DropGuard::schema(&schema);
    let _database_guard = DropGuard::database(&database);
    let drop_database = format!("drop database if exists {database} with (force)");
    run(&mut s, &format!("drop schema if exists {schema} cascade")).await;
    run(&mut s, &drop_database).await;
    // By name, each view comes before the one it reads.
    for ddl in [
        "create schema {s}",
        "create sequence {s}.\"Invoice No\" as integer increment by 5 start with 100000 cache 3 cycle",
        "comment on sequence {s}.\"Invoice No\" is 'invoices'",
        "create table {s}.t (a int primary key, b text, \
         n int default nextval('{s}.\"Invoice No\"'), owned bigint)",
        "create sequence {s}.of_column owned by {s}.t.owned",
        "create view {s}.next_invoice as select nextval('{s}.\"Invoice No\"') as n",
        "comment on table {s}.t is 'things'",
        "comment on column {s}.t.b is 'the user''s\n\"label\"'",
        "create table {s}.parts (at date) partition by range (at)",
        "create view {s}.over_parts as select at from {s}.parts",
        "create view {s}.z_base as select a, b from {s}.t",
        "create materialized view {s}.m as select a, b from {s}.z_base",
        "create unique index m_a on {s}.m (a)",
        "create view {s}.a_top as select a from {s}.z_base union select a from {s}.m",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let script = schema_ddl(Engine::Postgres, &mut s, &schema)
        .await
        .expect("scripts");
    run(
        &mut s,
        &format!("create database {database} template template0"),
    )
    .await;

    config.database.clone_from(&database);
    let target = connect(&config, Some(&password)).await.expect("connects");
    let mut tab = QueryTab::new(Box::new(target), &config, TxMode::Auto);
    let ran = tab.run_script(&script, ScriptMode::SingleTransaction).await;
    drop(tab);
    let mut copy = connect(&config, Some(&password)).await.expect("connects");
    let mut views = Vec::new();
    for name in ["z_base", "m", "a_top"] {
        views.push((
            s.describe_view(&schema, name).await.unwrap(),
            copy.describe_view(&schema, name).await.unwrap(),
        ));
    }
    let table = (
        s.table_definition(&schema, "t").await.unwrap(),
        copy.table_definition(&schema, "t").await.unwrap(),
    );
    let sequences = (
        s.sequence_definitions(&schema).await.unwrap(),
        copy.sequence_definitions(&schema).await.unwrap(),
    );
    let next_invoice = copy.describe_view(&schema, "next_invoice").await.unwrap();
    let over_parts = copy.describe_view(&schema, "over_parts").await.unwrap();
    let definition = copy.table_definition(&schema, "m").await.unwrap();
    drop(copy);

    assert!(
        ran.first_error().is_none() && ran.not_run == 0,
        "{:?}\n{script}",
        ran.first_error()
    );
    for (original, copy) in views {
        assert!(original.is_some(), "{script}");
        assert_eq!(copy, original, "{script}");
    }
    let (original, copied) = table;
    let original = original.expect("the table");
    assert_eq!(original.comment.as_deref(), Some("things"));
    assert!(original.columns[1].comment.is_some());
    assert_eq!(copied, Some(original), "{script}");
    let (original, copied) = sequences;
    let names: Vec<&str> = original.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Invoice No", "of_column"]);
    assert_eq!(copied, original, "{script}");
    assert!(next_invoice.is_some(), "{script}");
    assert!(over_parts.is_some(), "{script}");
    let indexes = definition.expect("the materialized view").indexes;
    assert_eq!(indexes.len(), 1);
    assert_eq!(indexes[0].name, "m_a");
}

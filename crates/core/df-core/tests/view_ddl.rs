//! View scripts run against a real server. Runs when `DF_TEST_PG_PORT` is set; see
//! `df-driver-postgres/tests/postgres.rs` for the variables.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use df_core::{CoreError, view_ddl};
use df_driver_api::{ConnectionConfig, Engine, Session, SslMode, ViewDefinition};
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
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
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
    let drop = format!("drop schema if exists {from}, {to} cascade");
    run(&mut s, &drop).await;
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
    run(&mut s, &drop).await;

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

//! Dropping and renaming functions and procedures on a real PostgreSQL server. They run
//! when `DF_TEST_PG_PORT` is set; see `df-driver-postgres/tests/postgres.rs` for the
//! variables. Each test works in a schema of its own.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use df_core::{ConfirmAnswer, DbObject, ObjectAction, QueryTab, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};
use df_driver_postgres::{PgSession, connect};
use df_sql::ddl::RoutineKind;

fn config() -> Option<(ConnectionConfig, String)> {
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
    Some((config, var("DF_TEST_PG_PASSWORD", "postgres")))
}

async fn session() -> Option<PgSession> {
    let (config, password) = config()?;
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

async fn run(session: &mut PgSession, sql: &str) -> ExecOutcome {
    session
        .execute(sql, 100)
        .await
        .unwrap_or_else(|e| panic!("`{sql}` failed: {e}"))
}

/// A schema of the test's own, empty, and the session beside the one under test.
async fn schema(id: &str) -> Option<(String, PgSession)> {
    let mut other = session().await?;
    let name = format!("df_it_{id}_{}", std::process::id());
    run(&mut other, &format!("drop schema if exists {name} cascade")).await;
    run(&mut other, &format!("create schema {name}")).await;
    Some((name, other))
}

async fn drop_schema(session: &mut PgSession, name: &str) {
    run(session, &format!("drop schema {name} cascade")).await;
}

/// The schema's routines as `name(identity arguments)`, in order.
async fn routines(session: &mut PgSession, schema: &str) -> Vec<String> {
    let sql = format!(
        "select p.proname || '(' || pg_get_function_identity_arguments(p.oid) || ')' \
         from pg_proc p where p.pronamespace = '{schema}'::regnamespace order by 1"
    );
    match run(session, &sql).await {
        ExecOutcome::Rows(set) => set.rows.into_iter().flatten().flatten().collect(),
        ExecOutcome::Command { .. } => panic!("`{sql}` returned no rows"),
    }
}

/// Confirms the action in a query tab and expects the server to accept it.
async fn act(action: ObjectAction) {
    let confirmation = action.preview(Engine::Postgres).unwrap();
    let statement = confirmation.statement().to_owned();
    let (config, _) = config().unwrap();
    let session = Box::new(session().await.unwrap());
    let mut tab = QueryTab::new(session, &config, TxMode::Auto);
    let result = confirmation
        .answer(ConfirmAnswer::Run, &mut tab)
        .await
        .unwrap();
    assert!(result.outcome.is_ok(), "{statement}: {:?}", result.outcome);
}

fn routine(schema: &str, kind: RoutineKind, name: &str, arguments: &str) -> DbObject {
    DbObject::Routine {
        schema: schema.to_owned(),
        name: name.to_owned(),
        kind,
        arguments: arguments.to_owned(),
    }
}

fn drop_of(object: DbObject, if_exists: bool) -> ObjectAction {
    ObjectAction::Drop {
        object,
        if_exists,
        cascade: false,
    }
}

async fn create_overloads(session: &mut PgSession, schema: &str) {
    for argument in ["integer", "text"] {
        let sql = format!(
            "create function {schema}.f({argument}) returns int language sql as 'select 1'"
        );
        run(session, &sql).await;
    }
}

#[tokio::test]
async fn dropping_one_overload_leaves_the_other() {
    let Some((schema, mut other)) = schema("act_overload").await else {
        return;
    };
    create_overloads(&mut other, &schema).await;
    let listed = routines(&mut other, &schema).await;
    assert_eq!(listed, ["f(integer)", "f(text)"]);

    let object = routine(&schema, RoutineKind::Function, "f", "integer");
    act(drop_of(object, false)).await;

    assert_eq!(routines(&mut other, &schema).await, ["f(text)"]);
    drop_schema(&mut other, &schema).await;
}

#[tokio::test]
async fn renames_one_overload() {
    let Some((schema, mut other)) = schema("act_rename").await else {
        return;
    };
    create_overloads(&mut other, &schema).await;

    act(ObjectAction::Rename {
        object: routine(&schema, RoutineKind::Function, "f", "text"),
        new_name: "New F".to_owned(),
    })
    .await;

    let listed = routines(&mut other, &schema).await;
    assert_eq!(listed, ["New F(text)", "f(integer)"]);
    drop_schema(&mut other, &schema).await;
}

/// Argument names and modes are part of what the catalog prints.
#[tokio::test]
async fn drops_a_procedure_named_by_the_catalogs_arguments() {
    let Some((schema, mut other)) = schema("act_procedure").await else {
        return;
    };
    let sql =
        format!("create procedure {schema}.p(a integer, inout b text) language sql as 'select b'");
    run(&mut other, &sql).await;
    let listed = routines(&mut other, &schema).await;
    let arguments = listed[0]
        .strip_prefix("p(")
        .and_then(|rest| rest.strip_suffix(')'))
        .expect("one procedure, listed with its arguments");

    let object = routine(&schema, RoutineKind::Procedure, "p", arguments);
    act(drop_of(object, false)).await;

    assert!(routines(&mut other, &schema).await.is_empty());
    drop_schema(&mut other, &schema).await;
}

#[tokio::test]
async fn if_exists_forgives_a_missing_routine() {
    let Some((schema, mut other)) = schema("act_missing").await else {
        return;
    };
    for kind in [RoutineKind::Function, RoutineKind::Procedure] {
        act(drop_of(routine(&schema, kind, "missing", ""), true)).await;
    }
    drop_schema(&mut other, &schema).await;
}

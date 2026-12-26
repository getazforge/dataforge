//! Dropping, renaming and truncating from the database tree on a real MySQL server. They
//! run when `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each
//! test works in objects of its own.
//!
//! Dropping a database also needs `DF_TEST_MYSQL_CREATE_DATABASE`, set where the account
//! may create `df_it_*` databases, and dropping a function
//! `DF_TEST_MYSQL_CREATE_FUNCTION`, set where it may create functions.

use super::support::{DropOnExit, connect_test, run, session, test_server, var};
use super::table::table;
use super::turn::shared_turn;
use df_core::{ConfirmAnswer, DbObject, ObjectAction, QueryTab, TxMode};
use df_driver_api::{Engine, ExecOutcome, Row, SchemaObjects, Session};
use df_driver_mysql::MySqlSession;
use df_sql::ddl::RoutineKind;

/// Confirms the action in a query tab and expects the server to accept it.
async fn act(action: ObjectAction) {
    let confirmation = action.preview(Engine::MySql).unwrap();
    let statement = confirmation.statement().to_owned();
    let (config, _) = test_server(false).unwrap();
    let session = Box::new(connect_test(false).await.unwrap());
    let mut tab = QueryTab::new(session, &config, TxMode::Auto);
    let result = confirmation
        .answer(ConfirmAnswer::Run, &mut tab)
        .await
        .unwrap();
    assert!(result.outcome.is_ok(), "{statement}: {:?}", result.outcome);
}

fn database() -> String {
    var("DF_TEST_MYSQL_DB", "shop")
}

async fn listed(session: &mut MySqlSession) -> SchemaObjects {
    session.list_schema(&database()).await.unwrap()
}

fn has_table(objects: &SchemaObjects, name: &str) -> bool {
    objects.tables.iter().any(|table| table.name == name)
}

fn has_view(objects: &SchemaObjects, name: &str) -> bool {
    objects.views.iter().any(|view| view == name)
}

async fn rows(session: &mut MySqlSession, sql: &str) -> Vec<Row> {
    match run(session, sql).await {
        ExecOutcome::Rows(set) => set.rows,
        ExecOutcome::Command { .. } => panic!("`{sql}` returned no rows"),
    }
}

/// A view over `table`, and the guard that drops it.
async fn view_over(session: &mut MySqlSession, table: &str) -> (String, DropOnExit) {
    let view = format!("{table}_v");
    let cleanup = DropOnExit::new([format!("view {view}")]);
    run(
        session,
        &format!("create view {view} as select n from {table}"),
    )
    .await;
    (view, cleanup)
}

fn table_object(name: &str) -> DbObject {
    DbObject::Table {
        schema: database(),
        name: name.to_owned(),
    }
}

fn view_object(name: &str) -> DbObject {
    DbObject::View {
        schema: database(),
        name: name.to_owned(),
    }
}

fn drop_of(object: DbObject) -> ObjectAction {
    ObjectAction::Drop {
        object,
        if_exists: false,
        cascade: false,
    }
}

#[tokio::test]
async fn drops_a_table_and_a_view() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = table("act_drop", "(n int)").await else {
        return;
    };
    let (view, _view_cleanup) = view_over(&mut other, &table).await;
    let before = listed(&mut other).await;
    assert!(has_table(&before, &table) && has_view(&before, &view));

    act(drop_of(view_object(&view))).await;
    act(drop_of(table_object(&table))).await;

    let after = listed(&mut other).await;
    assert!(!has_table(&after, &table) && !has_view(&after, &view));
}

#[tokio::test]
async fn renames_a_table() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = table("act_rename", "(n int)").await else {
        return;
    };
    let new_name = format!("{table} `New");
    let _renamed_cleanup = DropOnExit::new([format!("table `{table} ``New`")]);

    act(ObjectAction::Rename {
        object: table_object(&table),
        new_name: new_name.clone(),
    })
    .await;

    let after = listed(&mut other).await;
    assert!(has_table(&after, &new_name) && !has_table(&after, &table));
}

#[tokio::test]
async fn renames_a_view_that_still_selects() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = table("act_view", "(n int)").await else {
        return;
    };
    run(&mut other, &format!("insert into {table} values (7)")).await;
    let (view, _view_cleanup) = view_over(&mut other, &table).await;
    let new_name = format!("{view}_new");
    let _renamed_cleanup = DropOnExit::new([format!("view {new_name}")]);

    act(ObjectAction::Rename {
        object: view_object(&view),
        new_name: new_name.clone(),
    })
    .await;

    let after = listed(&mut other).await;
    assert!(has_view(&after, &new_name) && !has_view(&after, &view));
    let selected = rows(&mut other, &format!("select n from {new_name}")).await;
    assert_eq!(selected, [[Some("7".to_owned())]]);
}

#[tokio::test]
async fn a_truncate_empties_the_table_and_restarts_its_ids() {
    let _turn = shared_turn().await;
    let definition = "(id int auto_increment primary key, n int)";
    let Some((table, _cleanup, mut other)) = table("act_truncate", definition).await else {
        return;
    };
    let insert = format!("insert into {table} (n) values (1), (2), (3)");
    run(&mut other, &insert).await;

    act(ObjectAction::Truncate {
        schema: database(),
        table: table.clone(),
        restart_identity: true,
    })
    .await;

    let count = format!("select count(*) from {table}");
    assert_eq!(rows(&mut other, &count).await, [[Some("0".to_owned())]]);
    run(&mut other, &format!("insert into {table} (n) values (4)")).await;
    let ids = format!("select id from {table}");
    assert_eq!(rows(&mut other, &ids).await, [[Some("1".to_owned())]]);
}

fn routine_object(kind: RoutineKind, name: &str) -> DbObject {
    DbObject::Routine {
        schema: database(),
        name: name.to_owned(),
        kind,
        arguments: String::new(),
    }
}

/// How many routines of the database have this name.
async fn routines_named(session: &mut MySqlSession, name: &str) -> Vec<Row> {
    let sql = format!(
        "select count(*) from information_schema.routines \
         where routine_schema = database() and routine_name = '{name}'"
    );
    rows(session, &sql).await
}

#[tokio::test]
async fn drops_a_procedure() {
    let _turn = shared_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let name = format!("df_it_act_p_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("procedure {name}")]);
    run(&mut other, &format!("create procedure {name}() select 1")).await;
    assert_eq!(
        routines_named(&mut other, &name).await,
        [[Some("1".to_owned())]]
    );

    act(drop_of(routine_object(RoutineKind::Procedure, &name))).await;

    assert_eq!(
        routines_named(&mut other, &name).await,
        [[Some("0".to_owned())]]
    );
}

/// With binary logging on, creating a function takes `SUPER` or
/// `log_bin_trust_function_creators`, so this one is asked for.
#[tokio::test]
async fn drops_a_function() {
    let _turn = shared_turn().await;
    if std::env::var_os("DF_TEST_MYSQL_CREATE_FUNCTION").is_none() {
        eprintln!("DF_TEST_MYSQL_CREATE_FUNCTION is not set; skipping");
        return;
    }
    let Some(mut other) = session().await else {
        return;
    };
    let name = format!("df_it_act_f_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("function {name}")]);
    let create = format!("create function {name}() returns int deterministic return 1");
    run(&mut other, &create).await;
    assert_eq!(
        routines_named(&mut other, &name).await,
        [[Some("1".to_owned())]]
    );

    act(drop_of(routine_object(RoutineKind::Function, &name))).await;

    assert_eq!(
        routines_named(&mut other, &name).await,
        [[Some("0".to_owned())]]
    );
}

#[tokio::test]
async fn if_exists_forgives_a_missing_routine() {
    let _turn = shared_turn().await;
    if session().await.is_none() {
        return;
    }
    for kind in [RoutineKind::Function, RoutineKind::Procedure] {
        act(ObjectAction::Drop {
            object: routine_object(kind, "df_it_act_missing"),
            if_exists: true,
            cascade: false,
        })
        .await;
    }
}

#[tokio::test]
async fn drops_a_database_of_its_own() {
    let _turn = shared_turn().await;
    if std::env::var_os("DF_TEST_MYSQL_CREATE_DATABASE").is_none() {
        eprintln!("DF_TEST_MYSQL_CREATE_DATABASE is not set; skipping");
        return;
    }
    let Some(mut other) = session().await else {
        return;
    };
    let name = format!("df_it_act_db_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("database {name}")]);
    run(&mut other, &format!("create database {name}")).await;
    run(&mut other, &format!("create table {name}.t (n int)")).await;
    assert!(other.list_schemas().await.unwrap().contains(&name));

    act(drop_of(DbObject::Schema { name: name.clone() })).await;

    assert!(!other.list_schemas().await.unwrap().contains(&name));
}

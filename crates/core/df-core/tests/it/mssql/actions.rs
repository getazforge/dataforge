//! Dropping, renaming and truncating from the database tree on a real SQL Server. They
//! run when `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests. Each
//! test works in objects of its own.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "../../../drivers/df-driver-mssql/tests/support/mod.rs"]
mod support;

use df_core::{ConfirmAnswer, DbObject, ObjectAction, QueryTab, TxMode, TxState};
use df_driver_api::{Engine, Row, SchemaObjects, Session};
use df_driver_mssql::MssqlSession;
use df_sql::ddl::RoutineKind;
use df_sql::quote::mssql_ident;
use support::{DropOnExit, rows, run, session, test_server};
use tokio::sync::{Mutex, MutexGuard};

/// One test at a time: creating, renaming and dropping objects locks catalog rows, which
/// another test's listing reads, and SQL Server ends one of the two as a deadlock victim.
static CATALOG: Mutex<()> = Mutex::const_new(());

/// The session beside the one under test, and the test's turn at the catalog. `None`
/// without a server. Declared first by each test, so that the turn is released after its
/// objects are dropped.
async fn server() -> Option<(MutexGuard<'static, ()>, MssqlSession)> {
    let turn = CATALOG.lock().await;
    Some((turn, session().await?))
}

/// A name no other test run uses.
fn unique(id: &str) -> String {
    format!("df_it_{id}_{}", std::process::id())
}

/// `[dbo].[name]`.
fn dbo(name: &str) -> String {
    format!("{}.{}", mssql_ident("dbo"), mssql_ident(name))
}

/// Creates `dbo.{name}` and returns the guard that drops it.
async fn create(other: &mut MssqlSession, kind: &str, name: &str, body: &str) -> DropOnExit {
    let cleanup = DropOnExit::new([format!("{kind} {}", dbo(name))]);
    run(other, &format!("create {kind} {} {body}", dbo(name))).await;
    cleanup
}

async fn tab(mode: TxMode) -> QueryTab {
    let (config, _) = test_server().unwrap();
    let session = Box::new(session().await.unwrap());
    QueryTab::new(session, &config, mode)
}

/// Confirms the action in `tab`: `Err` holds the server's message.
async fn confirm(action: &ObjectAction, tab: &mut QueryTab) -> Result<(), String> {
    let confirmation = action.preview(Engine::SqlServer).unwrap();
    let result = confirmation.answer(ConfirmAnswer::Run, tab).await.unwrap();
    result
        .outcome
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn act(action: ObjectAction) {
    let mut tab = tab(TxMode::Auto).await;
    let outcome = confirm(&action, &mut tab).await;
    assert_eq!(outcome, Ok(()), "{action:?}");
}

async fn listed(session: &mut MssqlSession) -> SchemaObjects {
    session.list_schema("dbo").await.unwrap()
}

fn has_table(objects: &SchemaObjects, name: &str) -> bool {
    objects.tables.iter().any(|table| table.name == name)
}

fn has_view(objects: &SchemaObjects, name: &str) -> bool {
    objects.views.iter().any(|view| view == name)
}

async fn stored(session: &mut MssqlSession, sql: &str) -> Vec<Row> {
    rows(session, sql).await.rows
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}

fn table_object(name: &str) -> DbObject {
    DbObject::Table {
        schema: "dbo".to_owned(),
        name: name.to_owned(),
    }
}

fn view_object(name: &str) -> DbObject {
    DbObject::View {
        schema: "dbo".to_owned(),
        name: name.to_owned(),
    }
}

fn drop_of(object: DbObject, if_exists: bool) -> ObjectAction {
    ObjectAction::Drop {
        object,
        if_exists,
        cascade: false,
    }
}

fn truncate_of(table: &str) -> ObjectAction {
    ObjectAction::Truncate {
        schema: "dbo".to_owned(),
        table: table.to_owned(),
        restart_identity: true,
    }
}

#[tokio::test]
async fn drops_a_table_and_a_view_with_and_without_if_exists() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    for (id, if_exists) in [("drop", false), ("drop_if", true)] {
        let table = unique(id);
        let view = format!("{table}_v");
        let _table_cleanup = create(&mut other, "table", &table, "(n int)").await;
        let body = format!("as select n from {}", dbo(&table));
        let _view_cleanup = create(&mut other, "view", &view, &body).await;
        let before = listed(&mut other).await;
        assert!(has_table(&before, &table) && has_view(&before, &view));

        act(drop_of(view_object(&view), if_exists)).await;
        act(drop_of(table_object(&table), if_exists)).await;

        let after = listed(&mut other).await;
        assert!(!has_table(&after, &table) && !has_view(&after, &view));
    }
}

#[tokio::test]
async fn drops_a_function_and_a_procedure_with_and_without_if_exists() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    for (id, if_exists) in [("routine", false), ("routine_if", true)] {
        let function = format!("{}_f", unique(id));
        let procedure = format!("{}_p", unique(id));
        let body = "() returns int as begin return 1 end";
        let _function_cleanup = create(&mut other, "function", &function, body).await;
        let _procedure_cleanup = create(&mut other, "procedure", &procedure, "as select 1").await;
        let sql = format!(
            "select count(*) from sys.objects where schema_id = schema_id('dbo') \
             and name in ('{function}', '{procedure}')"
        );
        assert_eq!(stored(&mut other, &sql).await, [row(&["2"])]);

        for (kind, name) in [
            (RoutineKind::Function, function),
            (RoutineKind::Procedure, procedure),
        ] {
            let routine = DbObject::Routine {
                schema: "dbo".to_owned(),
                name,
                kind,
                arguments: String::new(),
            };
            act(drop_of(routine, if_exists)).await;
        }

        assert_eq!(stored(&mut other, &sql).await, [row(&["0"])]);
    }
}

#[tokio::test]
async fn only_if_exists_forgives_a_missing_table() {
    let Some((_turn, _other)) = server().await else {
        return;
    };
    let missing = unique("missing");
    let mut tab = tab(TxMode::Auto).await;

    let refused = confirm(&drop_of(table_object(&missing), false), &mut tab).await;
    let message = refused.expect_err("there is no such table");
    assert!(message.contains(&missing), "{message}");

    let forgiven = confirm(&drop_of(table_object(&missing), true), &mut tab).await;
    assert_eq!(forgiven, Ok(()));
}

#[tokio::test]
async fn a_truncate_empties_the_table_and_reseeds_its_identity() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let table = unique("truncate");
    let definition = "(id int identity primary key, n int)";
    let _cleanup = create(&mut other, "table", &table, definition).await;
    let name = dbo(&table);
    run(
        &mut other,
        &format!("insert into {name} values (1), (2), (3)"),
    )
    .await;

    act(truncate_of(&table)).await;

    run(&mut other, &format!("insert into {name} values (4)")).await;
    let sql = format!("select id, n from {name}");
    assert_eq!(stored(&mut other, &sql).await, [row(&["1", "4"])]);
}

#[tokio::test]
async fn a_truncate_of_a_referenced_table_changes_nothing() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let parent = unique("parent");
    let child = unique("child");
    let _parent_cleanup = create(&mut other, "table", &parent, "(id int primary key)").await;
    let definition = format!("(parent int references {})", dbo(&parent));
    // Declared after its parent, so dropped before it.
    let _child_cleanup = create(&mut other, "table", &child, &definition).await;
    run(
        &mut other,
        &format!("insert into {} values (1)", dbo(&parent)),
    )
    .await;
    let mut tab = tab(TxMode::Auto).await;

    let refused = confirm(&truncate_of(&parent), &mut tab).await;

    let message = refused.expect_err("a foreign key references it");
    assert!(message.contains("FOREIGN KEY"), "{message}");
    let sql = format!("select id from {}", dbo(&parent));
    assert_eq!(stored(&mut other, &sql).await, [row(&["1"])]);
}

#[tokio::test]
async fn renames_a_table_and_a_view_with_awkward_names() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let base = unique("rename");
    let table = format!("{base} a]'.b");
    let new_table = format!("{base} New].'t");
    let view = format!("{base} v]'.w");
    let new_view = format!("{base} New].'v");
    let _renamed_table_cleanup = DropOnExit::new([format!("table {}", dbo(&new_table))]);
    let _table_cleanup = create(&mut other, "table", &table, "(n int)").await;
    let _renamed_view_cleanup = DropOnExit::new([format!("view {}", dbo(&new_view))]);
    let _view_cleanup = create(&mut other, "view", &view, "as select 7 as n").await;

    let rename = |object, new_name: &str| ObjectAction::Rename {
        object,
        new_name: new_name.to_owned(),
    };
    act(rename(table_object(&table), &new_table)).await;
    act(rename(view_object(&view), &new_view)).await;

    let after = listed(&mut other).await;
    assert!(has_table(&after, &new_table) && !has_table(&after, &table));
    assert!(has_view(&after, &new_view) && !has_view(&after, &view));
    let sql = format!("select n from {}", dbo(&new_view));
    assert_eq!(stored(&mut other, &sql).await, [row(&["7"])]);
}

/// `[s].[t]` also reads as column `t` of a table `s` in the default schema.
#[tokio::test]
async fn renames_a_table_whose_name_also_reads_as_a_column() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let name = unique("both");
    let _schema_cleanup = DropOnExit::new([
        format!("table {name}.t"),
        format!("table {name}.u"),
        format!("schema {name}"),
    ]);
    run(&mut other, &format!("create schema {name}")).await;
    run(&mut other, &format!("create table {name}.t (n int)")).await;
    let _cleanup = create(&mut other, "table", &name, "(t int)").await;

    act(ObjectAction::Rename {
        object: DbObject::Table {
            schema: name.clone(),
            name: "t".to_owned(),
        },
        new_name: "u".to_owned(),
    })
    .await;

    let after = other.list_schema(&name).await.unwrap();
    assert!(has_table(&after, "u") && !has_table(&after, "t"));
}

#[tokio::test]
async fn drops_an_empty_schema() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let name = unique("schema");
    let _cleanup = DropOnExit::new([format!("schema {name}")]);
    run(&mut other, &format!("create schema {name}")).await;
    assert!(other.list_schemas().await.unwrap().contains(&name));

    act(drop_of(DbObject::Schema { name: name.clone() }, false)).await;

    assert!(!other.list_schemas().await.unwrap().contains(&name));
}

#[tokio::test]
async fn a_drop_in_a_manual_tab_waits_for_the_commit() {
    let Some((_turn, mut other)) = server().await else {
        return;
    };
    let table = unique("manual");
    let _cleanup = create(&mut other, "table", &table, "(n int)").await;
    run(&mut other, "set lock_timeout 100").await;
    let select = format!("select n from {}", dbo(&table));
    let action = drop_of(table_object(&table), false);
    let mut tab = tab(TxMode::Manual).await;

    for commit in [false, true] {
        assert_eq!(confirm(&action, &mut tab).await, Ok(()));
        assert_eq!(tab.tx_state(), TxState::InTransaction);
        // Another session waits for the transaction: the drop is not stored.
        let waiting = other.execute(&select, 1).await.expect_err("locked");
        assert!(
            waiting.to_string().contains("Lock request time out"),
            "{waiting}"
        );

        if commit {
            tab.commit().await.unwrap();
        } else {
            tab.rollback().await.unwrap();
            assert!(has_table(&listed(&mut other).await, &table));
        }
    }
    assert!(!has_table(&listed(&mut other).await, &table));
}

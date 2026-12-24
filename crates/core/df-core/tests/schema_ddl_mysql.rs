//! The script of a MySQL database run on a real server creates the same database. They
//! run when `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests.
//!
//! Dropping a database and creating it again also needs `DF_TEST_MYSQL_CREATE_DATABASE`,
//! set where the account may create `df_it_*` databases. Without it, one test still runs
//! the statements of its own objects in the test database.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

#[path = "../../../drivers/df-driver-mysql/tests/support/mod.rs"]
mod support;

use df_core::schema_ddl;
use df_driver_api::{Engine, SchemaDefaults, Session, TableDefinition, ViewDefinition};
use df_driver_mysql::MySqlSession;
use support::{DropOnExit, run, session, var};
use tokio::sync::Mutex;

/// Held by a test that scripts the test database, so that no other one changes it while
/// it is read.
static TEST_DATABASE: Mutex<()> = Mutex::const_new(());

async fn script(session: &mut MySqlSession, database: &str) -> String {
    schema_ddl(Engine::MySql, session, database).await.unwrap()
}

async fn run_all<'a>(session: &mut MySqlSession, statements: impl IntoIterator<Item = &'a str>) {
    for statement in statements {
        run(session, statement).await;
    }
}

fn statements(script: &str) -> impl Iterator<Item = &str> {
    df_sql::split(script).into_iter().map(|found| found.text)
}

/// Two tables that point at each other, one that points at itself and at one of them,
/// and a view over another view. Names sort against the order they have to be created in.
fn objects(database: &str, prefix: &str) -> Vec<String> {
    let name = |object: &str| format!("{database}.{prefix}{object}");
    let (a, b, c) = (name("a"), name("b"), name("c"));
    let (top, base) = (name("v_a"), name("v_b"));
    vec![
        format!(
            "create table {c} (id int primary key, code varchar(10), \
             label varchar(10) collate latin1_bin)"
        ),
        format!(
            "create table {b} (id int primary key, c_id int, a_id int, \
             constraint {prefix}b_c foreign key (c_id) references {c} (id))"
        ),
        format!(
            "create table {a} (id int primary key, b_id int, up int, \
             constraint {prefix}a_b foreign key (b_id) references {b} (id) on delete cascade, \
             constraint {prefix}a_up foreign key (up) references {a} (id))"
        ),
        format!(
            "alter table {b} add constraint {prefix}b_a foreign key (a_id) references {a} (id)"
        ),
        format!("create view {base} as select id, code from {c}"),
        format!("create view {top} as select code from {base} where id > 0"),
    ]
}

#[derive(Debug, PartialEq)]
struct Found {
    tables: Vec<TableDefinition>,
    views: Vec<ViewDefinition>,
}

async fn found(session: &mut MySqlSession, database: &str, prefix: &str) -> Found {
    let mut tables = Vec::new();
    for table in ["a", "b", "c"] {
        let name = format!("{prefix}{table}");
        let definition = session.table_definition(database, &name).await.unwrap();
        tables.push(definition.unwrap());
    }
    let mut views = Vec::new();
    for view in ["v_a", "v_b"] {
        let name = format!("{prefix}{view}");
        let definition = session.describe_view(database, &name).await.unwrap();
        views.push(definition.unwrap());
    }
    Found { tables, views }
}

#[tokio::test]
async fn the_statements_create_the_objects_again() {
    let Some(mut other) = session().await else {
        return;
    };
    let _reading = TEST_DATABASE.lock().await;
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let prefix = format!("df_it_sddl_{}_", std::process::id());
    let name = |object: &str| format!("{prefix}{object}");
    let (a, b, c) = (name("a"), name("b"), name("c"));
    let (top, base) = (name("v_a"), name("v_b"));
    // Tables that point at each other can only be dropped by one statement.
    let drops = [
        format!("view {top}, {base}"),
        format!("table {a}, {b}, {c}"),
    ];
    let _cleanup = DropOnExit::new(drops.clone());
    for statement in objects(&database, &prefix) {
        run(&mut other, &statement).await;
    }
    let before = found(&mut other, &database, &prefix).await;

    let script = script(&mut other, &database).await;
    for object in &drops {
        run(&mut other, &format!("drop {object}")).await;
    }
    // The script also has whatever else the database holds, which is still there.
    let own = statements(&script).filter(|statement| {
        let object = statement
            .split_whitespace()
            .find(|word| word.starts_with('`'));
        object.is_some_and(|object| object.contains(&prefix))
    });
    run_all(&mut other, own).await;

    assert_eq!(
        found(&mut other, &database, &prefix).await,
        before,
        "{script}"
    );
}

#[tokio::test]
async fn the_script_creates_a_dropped_database_again() {
    if std::env::var_os("DF_TEST_MYSQL_CREATE_DATABASE").is_none() {
        eprintln!("DF_TEST_MYSQL_CREATE_DATABASE is not set; skipping");
        return;
    }
    let Some(mut other) = session().await else {
        return;
    };
    let database = format!("df_it_sddl_db_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("database {database}")]);
    run(
        &mut other,
        &format!("create database {database} character set latin1 collate latin1_general_cs"),
    )
    .await;
    for statement in objects(&database, "") {
        run(&mut other, &statement).await;
    }
    run(
        &mut other,
        &format!("create table {database}.parted (n int) partition by hash (n) partitions 2"),
    )
    .await;
    run(
        &mut other,
        &format!("create view {database}.on_parted as select n from {database}.parted"),
    )
    .await;
    let before = found(&mut other, &database, "").await;
    let defaults = other.schema_defaults(&database).await.unwrap();
    assert_eq!(
        defaults,
        Some(SchemaDefaults {
            character_set: "latin1".to_owned(),
            collation: "latin1_general_cs".to_owned(),
        })
    );
    let script = script(&mut other, &database).await;
    for left_out in ["parted", "on_parted"] {
        let noted = format!(": `{database}`.`{left_out}`\n");
        assert!(script.contains(&noted), "{script}");
    }

    run(&mut other, &format!("drop database {database}")).await;
    run_all(&mut other, statements(&script)).await;

    assert_eq!(found(&mut other, &database, "").await, before, "{script}");
    assert_eq!(other.schema_defaults(&database).await.unwrap(), defaults);
    let objects = other.list_schema(&database).await.unwrap();
    let tables: Vec<_> = objects.tables.iter().map(|table| &table.name).collect();
    assert_eq!(tables, ["a", "b", "c"], "{script}");
    assert_eq!(objects.views, ["v_a", "v_b"], "{script}");
}

#[tokio::test]
async fn a_view_that_reads_something_gone_is_left_out_with_its_readers() {
    let Some(mut other) = session().await else {
        return;
    };
    let _reading = TEST_DATABASE.lock().await;
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let prefix = format!("df_it_sddl_gone_{}_", std::process::id());
    let (table, first, second) = (
        format!("{prefix}t"),
        format!("{prefix}v_b"),
        format!("{prefix}v_a"),
    );
    let _cleanup = DropOnExit::new([
        format!("view {second}"),
        format!("view {first}"),
        format!("table {table}"),
    ]);
    run(&mut other, &format!("create table {table} (n int)")).await;
    run(
        &mut other,
        &format!("create view {first} as select n from {table}"),
    )
    .await;
    run(
        &mut other,
        &format!("create view {second} as select n from {first}"),
    )
    .await;
    run(&mut other, &format!("drop table {table}")).await;

    let script = script(&mut other, &database).await;

    for view in [&first, &second] {
        let noted = format!(": `{database}`.`{view}`\n");
        assert!(script.contains(&noted), "{script}");
        let created = format!("view `{database}`.`{view}`");
        assert!(!script.contains(&created), "{script}");
    }
}

//! The script of a table run on a real MySQL server creates the same table. They run when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each test works
//! in objects of its own.
//!
//! Copying into another database also needs `DF_TEST_MYSQL_CREATE_DATABASE`, set where
//! the account may create `df_it_*` databases.

use super::support::{DropOnExit, run, var};
use super::table::table;
use super::turn::shared_turn;
use df_core::{CoreError, table_ddl};
use df_driver_api::{Engine, ErrorKind, ExecOutcome, Session, TableDefinition};
use df_driver_mysql::MySqlSession;

fn database() -> String {
    var("DF_TEST_MYSQL_DB", "shop")
}

async fn ddl(session: &mut MySqlSession, table: &str, target: &str) -> Result<String, CoreError> {
    table_ddl(Engine::MySql, session, &database(), table, target).await
}

async fn definition(session: &mut MySqlSession, schema: &str, table: &str) -> TableDefinition {
    let found = session.table_definition(schema, table).await.unwrap();
    found.unwrap()
}

async fn run_script(session: &mut MySqlSession, script: &str) {
    run(session, script.strip_suffix(";\n").unwrap()).await;
}

/// The lines of `show create table`, in no order: it lists indexes as they were added. It
/// also shows what a definition might miss.
async fn created_as(session: &mut MySqlSession, table: &str) -> Vec<String> {
    let sql = format!("show create table {table}");
    let ExecOutcome::Rows(set) = run(session, &sql).await else {
        panic!("`{sql}` returned no rows");
    };
    let created = set.rows[0][1].clone().unwrap();
    let mut lines: Vec<String> = created
        .lines()
        .map(|line| line.trim_end_matches(',').to_owned())
        .collect();
    lines.sort();
    lines
}

/// A table with one of everything a script writes, and the one it references. The guards
/// drop the first before the second.
async fn full_table(id: &str) -> Option<(String, [DropOnExit; 2], MySqlSession)> {
    let (parent, parent_cleanup, mut other) =
        table(&format!("{id}_parent"), "(id int primary key)").await?;
    let name = format!("df_it_{id}_{}", std::process::id());
    let cleanup = DropOnExit::new([format!("table {name}")]);
    let definition = format!(
        "create table {name} (\
         id int unsigned not null auto_increment, \
         code varchar(20) collate utf8mb4_bin not null default 'it''s \\\\ é' \
           comment 'a ''quoted'' \\\\ comment', \
         title varchar(40), body text, \
         state enum('new', 'it''s') not null default 'it''s', \
         price decimal(6,2) default 1.5, flags bit(8) default b'101', \
         raw varbinary(8) default 0x610062, \
         at timestamp(3) not null default current_timestamp(3) \
           on update current_timestamp(3), \
         seen datetime on update current_timestamp, \
         label varchar(40) default (concat('é€', 'a''b\\\\c')), \
         twice decimal(8,2) as (price * 2) virtual not null comment 'generated', \
         place point not null srid 4326, \
         spot point as (place) stored not null srid 4326, \
         parent_id int, up int unsigned, \
         primary key (id) comment 'the ''key''', \
         unique key by_code (code(5), price), \
         unique key hidden (code, id) comment 'unseen' invisible, \
         unique key by_title ((lower(title))), \
         key by_price (price desc) comment 'down', \
         key by_label ((upper(label))) invisible, \
         fulltext key words (title, body), \
         spatial key near (place), \
         key for_parent (parent_id), \
         constraint `{name}_price` check (price >= 0), \
         constraint `{name}_state` check (state <> 'x') not enforced, \
         constraint `{name}_parent` foreign key (parent_id) references {parent} (id) \
           on delete set null on update cascade, \
         constraint `{name}_up` foreign key (up) references {name} (id)\
         ) comment 'every ''thing'' \\\\'"
    );
    run(&mut other, &definition).await;
    Some((name, [cleanup, parent_cleanup], other))
}

#[tokio::test]
async fn the_script_creates_a_dropped_table_again() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = full_table("ddl").await else {
        return;
    };
    let database = database();
    let before = definition(&mut other, &database, &table).await;
    let created = created_as(&mut other, &table).await;
    let script = ddl(&mut other, &table, &database).await.unwrap();

    run(&mut other, &format!("drop table {table}")).await;
    run_script(&mut other, &script).await;

    assert_eq!(definition(&mut other, &database, &table).await, before);
    assert_eq!(created_as(&mut other, &table).await, created, "{script}");
}

#[tokio::test]
async fn keeps_the_collations_of_a_table_with_its_own() {
    let _turn = shared_turn().await;
    let columns = "(a varchar(10), b varchar(10) collate utf8mb4_bin, n int) \
                   collate latin1_swedish_ci";
    let Some((table, _cleanup, mut other)) = table("ddl_collated", columns).await else {
        return;
    };
    let database = database();
    let before = definition(&mut other, &database, &table).await;
    let script = ddl(&mut other, &table, &database).await.unwrap();

    run(&mut other, &format!("drop table {table}")).await;
    run_script(&mut other, &script).await;

    let after = definition(&mut other, &database, &table).await;
    let collations: Vec<_> = after
        .columns
        .iter()
        .map(|column| column.collation.as_deref())
        .collect();
    assert_eq!(
        collations,
        [Some("latin1_swedish_ci"), Some("utf8mb4_bin"), None],
        "{script} {before:?}"
    );
}

#[tokio::test]
async fn copies_a_table_into_another_database() {
    let _turn = shared_turn().await;
    if std::env::var_os("DF_TEST_MYSQL_CREATE_DATABASE").is_none() {
        eprintln!("DF_TEST_MYSQL_CREATE_DATABASE is not set; skipping");
        return;
    }
    let Some((table, _cleanup, mut other)) = full_table("ddl_copy").await else {
        return;
    };
    let database = database();
    let target = format!("df_it_ddl_db_{}", std::process::id());
    let _target_cleanup = DropOnExit::new([format!("database {target}")]);
    run(&mut other, &format!("create database {target}")).await;

    let script = ddl(&mut other, &table, &target).await.unwrap();
    run_script(&mut other, &script).await;

    // Only the table's own database changes: in its indexes and its key to itself.
    let mut expected = definition(&mut other, &database, &table).await;
    for index in &mut expected.indexes {
        index.schema.clone_from(&target);
    }
    let own = (database.clone(), table.clone());
    for constraint in &mut expected.constraints {
        if constraint.references.as_ref() == Some(&own) {
            constraint.definition = constraint.definition.replace(
                &format!("`{database}`.`{table}`"),
                &format!("`{target}`.`{table}`"),
            );
            constraint.references = Some((target.clone(), table.clone()));
        }
    }
    assert_eq!(definition(&mut other, &target, &table).await, expected);
}

#[tokio::test]
async fn refuses_a_table_it_cannot_create_whole() {
    let _turn = shared_turn().await;
    let partitioned = "(n int) partition by hash (n) partitions 2";
    let Some((table, _cleanup, mut other)) = table("ddl_refused", partitioned).await else {
        return;
    };
    let database = database();
    let refused = ddl(&mut other, &table, &database).await;
    assert!(
        matches!(refused, Err(CoreError::NotAPlainTable(_))),
        "{refused:?}"
    );

    let view = format!("{table}_v");
    let _view_cleanup = DropOnExit::new([format!("view {view}")]);
    run(
        &mut other,
        &format!("create view {view} as select n from {table}"),
    )
    .await;
    let refused = ddl(&mut other, &view, &database).await;
    assert!(
        matches!(refused, Err(CoreError::NotAPlainTable(_))),
        "{refused:?}"
    );

    run(&mut other, &format!("drop table {table}")).await;
    run(
        &mut other,
        &format!("create table {table} (a int, b int invisible)"),
    )
    .await;
    let refused = ddl(&mut other, &table, &database).await;
    let kind = match &refused {
        Err(CoreError::Driver(error)) => Some(error.kind),
        _ => None,
    };
    assert_eq!(kind, Some(ErrorKind::Unsupported), "{refused:?}");

    let missing = ddl(&mut other, "df_it_nothing", &database).await;
    assert!(
        matches!(missing, Err(CoreError::TableNotFound(_))),
        "{missing:?}"
    );
}

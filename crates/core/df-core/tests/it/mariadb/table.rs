//! Creating, changing and scripting tables.

use super::{database, rows, table_name};
use crate::mysql::support::{DropOnExit, mariadb_session, run, server_of};
use df_core::{
    Column, ConfirmAnswer, QueryTab, ScriptConfirmation, TableChange, TableDesign, TableKey,
    TxMode, table_ddl,
};
use df_driver_api::{Engine, Session, TableDefinition};
use df_driver_mysql::MySqlSession;

/// Runs a confirmed script in a query tab.
async fn apply(confirmation: ScriptConfirmation) {
    let script = confirmation.script().to_owned();
    let (config, _) = server_of(Engine::MariaDb, false).unwrap();
    let mut tab = QueryTab::new(
        Box::new(mariadb_session().await.unwrap()),
        &config,
        TxMode::Auto,
    );
    let ran = confirmation
        .answer(ConfirmAnswer::Run, &mut tab)
        .await
        .unwrap();
    assert!(ran.first_error().is_none(), "{script}: {:?}", ran.summary());
}

/// The table as the server would create it again.
async fn created_as(session: &mut MySqlSession, table: &str) -> String {
    let created = rows(session, &format!("show create table {table}")).await;
    created[0][1].clone().unwrap()
}

async fn definition(session: &mut MySqlSession, table: &str) -> TableDefinition {
    let found = session.table_definition(&database(), table).await.unwrap();
    found.unwrap()
}

fn retype(name: &str, data_type: &str) -> TableChange {
    TableChange::RetypeColumn {
        name: name.to_owned(),
        data_type: data_type.to_owned(),
    }
}

#[tokio::test]
async fn creates_a_designed_table() {
    let Some(mut other) = mariadb_session().await else {
        return;
    };
    let (table, _cleanup) = table_name("design");
    let design = TableDesign {
        schema: database(),
        table: table.clone(),
        columns: vec![Column {
            name: "qty".to_owned(),
            data_type: "int".to_owned(),
            not_null: true,
        }],
        primary_key: TableKey::unnamed(vec!["qty".to_owned()]),
        checks: vec!["qty >= 0".to_owned()],
        ..TableDesign::default()
    };

    apply(ScriptConfirmation::create_table(Engine::MariaDb, &design).unwrap()).await;

    let created = created_as(&mut other, &table).await;
    assert!(created.contains("PRIMARY KEY (`qty`)"), "{created}");
    assert!(created.contains("CHECK (`qty` >= 0)"), "{created}");
}

/// The server drops a column's check when the column is redefined without it.
#[tokio::test]
async fn a_retype_keeps_the_checks_inside_the_columns() {
    let Some(mut other) = mariadb_session().await else {
        return;
    };
    let (table, _cleanup) = table_name("retype");
    run(
        &mut other,
        &format!(
            "create table {table} (n int not null default 3 comment 'x' check (n > 0), \
             doc json, state varchar(5) default 'it''s', \
             at datetime default current_timestamp on update current_timestamp, \
             uid varchar(40) default (uuid()), twice int as (n * 2) stored)"
        ),
    )
    .await;
    let before = created_as(&mut other, &table).await;
    let same: Vec<TableChange> = definition(&mut other, &table)
        .await
        .columns
        .iter()
        .map(|column| retype(&column.name, &column.type_name))
        .collect();

    modify(&mut other, &table, &same).await;
    assert_eq!(created_as(&mut other, &table).await, before);

    let rename = TableChange::RenameColumn {
        name: "doc".to_owned(),
        new_name: "body".to_owned(),
    };
    modify(&mut other, &table, &[rename, retype("body", "mediumtext")]).await;
    let created = created_as(&mut other, &table).await;
    let kept = "CHECK (json_valid(`body`))";
    assert!(created.contains("`body` mediumtext"), "{created}");
    assert!(created.contains(kept), "{created}");
}

async fn modify(other: &mut MySqlSession, table: &str, changes: &[TableChange]) {
    let confirmation =
        ScriptConfirmation::modify_table_on(Engine::MariaDb, other, &database(), table, changes)
            .await
            .unwrap();
    apply(confirmation).await;
}

#[tokio::test]
async fn the_script_creates_a_dropped_table_again() {
    let Some(mut other) = mariadb_session().await else {
        return;
    };
    let (parent, _parent_cleanup) = table_name("ddl_parent");
    // Dropped before its parent and its sequence.
    let sequence = format!("df_it_ddl_seq_{}", std::process::id());
    let _sequence_cleanup = DropOnExit::on(Engine::MariaDb, [format!("sequence {sequence}")]);
    let (table, _cleanup) = table_name("ddl");
    for sql in [
        format!("create sequence {sequence}"),
        format!("create table {parent} (id int primary key)"),
        format!(
            "create table {table} (id bigint default nextval({sequence}) primary key, \
             code varchar(20) collate utf8mb4_bin not null default 'it''s \\\\ é' \
               comment 'a ''quoted'' \\\\ comment', \
             word varchar(9) not null default 'null', empty varchar(9) default null, \
             qty int default 7 check (qty > 0), doc json, uid uuid default uuid(), \
             raw varbinary(8) default 0x610062, flags bit(8) default b'101', \
             at timestamp(3) not null default current_timestamp(3) \
               on update current_timestamp(3), \
             label varchar(40) default (concat('é€', 'a''b\\\\c')), \
             twice bigint as (qty * 2) virtual, \
             shout varchar(40) as (upper(concat(code, 'ñ'))) stored, \
             parent_id int, unique key by_code (code(5), qty), \
             key by_qty (qty desc) ignored comment 'down', key by_parent (parent_id), \
             constraint `{table}_c` check (qty < 100 and code <> 'x\\\\''y'), \
             constraint `{table}_p` foreign key (parent_id) references {parent} (id) \
               on delete set null) comment 'every thing'"
        ),
    ] {
        run(&mut other, &sql).await;
    }
    let before = definition(&mut other, &table).await;
    let created = created_as(&mut other, &table).await;
    let database = database();
    let script = table_ddl(Engine::MariaDb, &mut other, &database, &table, &database)
        .await
        .unwrap();

    run(&mut other, &format!("drop table {table}")).await;
    run(&mut other, script.strip_suffix(";\n").unwrap()).await;

    assert_eq!(definition(&mut other, &table).await, before, "{script}");
    let sorted = |created: &str| {
        let mut lines: Vec<String> = created
            .lines()
            .map(|line| line.trim_end_matches(',').to_owned())
            .collect();
        lines.sort();
        lines
    };
    // Indexes are listed as they were added.
    assert_eq!(
        sorted(&created_as(&mut other, &table).await),
        sorted(&created),
        "{script}"
    );
}

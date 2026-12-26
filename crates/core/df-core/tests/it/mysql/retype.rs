//! Changing a column's type on a real MySQL server keeps what the column had. They run
//! when `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each test
//! works in its own table.

use super::support::{connect_test, run, test_server, var};
use super::table::table;
use super::turn::shared_turn;
use df_core::{ConfirmAnswer, QueryTab, ScriptConfirmation, TableChange, TxMode};
use df_driver_api::{Engine, ExecOutcome, Session};
use df_driver_mysql::MySqlSession;

fn retype(name: &str, data_type: &str) -> TableChange {
    TableChange::RetypeColumn {
        name: name.to_owned(),
        data_type: data_type.to_owned(),
    }
}

/// Builds the script from what `other` reads and runs it in a query tab.
async fn modify(other: &mut MySqlSession, table: &str, changes: &[TableChange]) {
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let confirmation =
        ScriptConfirmation::modify_table_on(Engine::MySql, other, &database, table, changes)
            .await
            .unwrap();
    let script = confirmation.script().to_owned();
    let (config, _) = test_server(false).unwrap();
    let session = Box::new(connect_test(false).await.unwrap());
    let mut tab = QueryTab::new(session, &config, TxMode::Auto);
    let ran = confirmation
        .answer(ConfirmAnswer::Run, &mut tab)
        .await
        .unwrap();
    assert!(ran.first_error().is_none(), "{script}: {:?}", ran.summary());
}

/// The table as the server would create it again.
async fn created_as(session: &mut MySqlSession, table: &str) -> String {
    let sql = format!("show create table {table}");
    match run(session, &sql).await {
        ExecOutcome::Rows(set) => set.rows[0][1].clone().unwrap(),
        ExecOutcome::Command { .. } => panic!("`{sql}` returned no rows"),
    }
}

#[tokio::test]
async fn keeps_not_null_default_and_comment() {
    let _turn = shared_turn().await;
    let definition = "(n int not null default 7 comment 'x')";
    let Some((table, _cleanup, mut other)) = table("retype", definition).await else {
        return;
    };
    modify(&mut other, &table, &[retype("n", "bigint")]).await;

    let created = created_as(&mut other, &table).await;
    let column = "`n` bigint NOT NULL DEFAULT '7' COMMENT 'x'";
    assert!(created.contains(column), "{created}");
}

#[tokio::test]
async fn keeps_auto_increment_on_a_renamed_key() {
    let _turn = shared_turn().await;
    let definition = "(id int auto_increment primary key)";
    let Some((table, _cleanup, mut other)) = table("retype_key", definition).await else {
        return;
    };
    let rename = TableChange::RenameColumn {
        name: "id".to_owned(),
        new_name: "Key; `id".to_owned(),
    };
    modify(&mut other, &table, &[rename, retype("key; `id", "bigint")]).await;

    let created = created_as(&mut other, &table).await;
    let column = "`key; ``id` bigint NOT NULL AUTO_INCREMENT";
    assert!(created.contains(column), "{created}");
}

/// Retyping every column to the type it has must leave the table as it was.
#[tokio::test]
async fn a_retype_to_the_same_type_changes_nothing() {
    let _turn = shared_turn().await;
    let definition = "(\
        id int unsigned not null auto_increment primary key, \
        code varchar(20) collate utf8mb4_bin not null default 'it''s \\\\ é' \
          comment 'a ''quoted'' \\\\ comment', \
        legacy varchar(10) collate latin1_bin default '0x41', \
        state enum('new', 'it''s') not null default 'it''s', \
        price decimal(6,2) default 1.5, \
        flags bit(8) default b'101', \
        raw varbinary(8) default 0x610062, \
        pad binary(4) default 0x00ff, \
        blank varbinary(4) default '', \
        at timestamp(3) not null default current_timestamp(3) \
          on update current_timestamp(3), \
        seen datetime on update current_timestamp, \
        later datetime default (now() + interval 1 day), \
        uid char(36) default (uuid()), \
        label varchar(40) default (concat('é€', 'a''b\\\\c', '\\n')), \
        body text default ('x'), \
        twice decimal(8,2) as (price * 2) virtual not null comment 'generated', \
        shout varchar(40) as (upper(concat(code, 'ñ''s'))) stored, \
        place point srid 4326)";
    let Some((table, _cleanup, mut other)) = table("retype_same", definition).await else {
        return;
    };
    let before = created_as(&mut other, &table).await;
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let columns = other
        .table_definition(&database, &table)
        .await
        .unwrap()
        .unwrap()
        .columns;
    let changes: Vec<TableChange> = columns
        .iter()
        .map(|column| retype(&column.name, &column.type_name))
        .collect();

    modify(&mut other, &table, &changes).await;

    assert_eq!(created_as(&mut other, &table).await, before);
}

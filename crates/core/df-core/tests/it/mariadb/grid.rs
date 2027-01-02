//! Editing rows through the grid.

use super::{database, rows, table_name};
use crate::mysql::support::{mariadb_session, run};
use crate::{full_text, related};
use df_core::TableGrid;
use df_core::grid::Staged;
use df_driver_api::{Engine, Session};

#[tokio::test]
async fn edits_inserts_and_deletes_rows() {
    let Some(mut other) = mariadb_session().await else {
        return;
    };
    let (table, _cleanup) = table_name("grid");
    for sql in [
        format!(
            "create table {table} (id int primary key auto_increment, raw varbinary(8), label varchar(9))"
        ),
        format!("insert into {table} values (1, 0x00FF, 'a'), (2, null, 'b')"),
    ] {
        run(&mut other, &sql).await;
    }
    let own = Box::new(mariadb_session().await.unwrap());
    let mut grid = TableGrid::open(own, Engine::MariaDb, &database(), &table, 100)
        .await
        .unwrap();

    grid.edit_cell(0, "raw", Some("0x41".into())).unwrap();
    grid.edit_cell(0, "label", Some("it's".into())).unwrap();
    grid.delete_row(1).unwrap();
    grid.insert_row(Vec::<(String, Staged)>::new()).unwrap();
    grid.submit().await.unwrap();

    let stored = rows(
        &mut other,
        &format!("select id, hex(raw), label from {table} order by id"),
    )
    .await;
    let cells = |row: [Option<&str>; 3]| row.map(|cell| cell.map(str::to_owned)).to_vec();
    assert_eq!(
        stored,
        [
            cells([Some("1"), Some("41"), Some("it's")]),
            cells([Some("3"), None, None]),
        ]
    );
}

#[tokio::test]
async fn a_text_is_found_in_any_column() {
    let Some(mut session) = mariadb_session().await else {
        return;
    };
    let (table, _cleanup) = table_name("text");
    for sql in [
        format!("create table {table} (id int, note varchar(20), raw blob)"),
        format!("insert into {table} {}", full_text::ROWS),
    ] {
        run(&mut session, &sql).await;
    }
    full_text::check(Engine::MariaDb, &mut session, &database(), &table).await;
}

#[tokio::test]
async fn foreign_keys_are_followed_from_both_ends() {
    let Some(mut other) = mariadb_session().await else {
        return;
    };
    let (parent, _parent) = table_name("rel_to");
    let (child, _child) = table_name("rel_from");
    for sql in related::script(&parent, &child, ("varbinary(4)", "0x00FF", "0x01")) {
        run(&mut other, &sql).await;
    }
    let open = async || Box::new(mariadb_session().await.unwrap()) as Box<dyn Session>;
    related::check(Engine::MariaDb, &database(), (&parent, &child), open).await;
}

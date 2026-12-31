//! Editing MySQL's columns of bytes through the grid, against a real server. They run
//! when `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each test
//! works in its own table.

use super::support::{DropOnExit, run, session, var};
use super::table::table;
use super::turn::shared_turn;
use crate::{clauses, full_text, related};
use df_core::TableGrid;
use df_driver_api::{Engine, ExecOutcome, Row, Session};
use df_driver_mysql::MySqlSession;

/// Keys that are not UTF-8, so that nothing can pass them on as text.
const FIRST: &str = "0x00FF0000000000000000000000000001";
const SECOND: &str = "0x00FF0000000000000000000000000002";

async fn open(table: &str) -> TableGrid {
    let session = Box::new(session().await.unwrap());
    let database = var("DF_TEST_MYSQL_DB", "shop");
    TableGrid::open(session, Engine::MySql, &database, table, 100)
        .await
        .unwrap()
}

async fn rows(session: &mut MySqlSession, sql: &str) -> Vec<Row> {
    match run(session, sql).await {
        ExecOutcome::Rows(set) => set.rows,
        ExecOutcome::Command { .. } => Vec::new(),
    }
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}

/// A table keyed by `binary(16)` holding [`FIRST`] and [`SECOND`].
async fn keyed_by_bytes(id: &str) -> Option<(String, DropOnExit, MySqlSession)> {
    let (table, cleanup, mut other) =
        table(id, "(id binary(16) primary key, label varchar(10))").await?;
    let insert = format!("insert into {table} values ({FIRST}, 'a'), ({SECOND}, 'b')");
    run(&mut other, &insert).await;
    Some((table, cleanup, other))
}

#[tokio::test]
async fn edits_exactly_the_row_of_a_binary_key() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = keyed_by_bytes("key_edit").await else {
        return;
    };
    let mut grid = open(&table).await;
    grid.edit_cell(1, "label", Some("edited".into())).unwrap();
    grid.submit().await.unwrap();

    let stored = rows(
        &mut other,
        &format!("select label from {table} order by id"),
    )
    .await;
    assert_eq!(stored, [row(&["a"]), row(&["edited"])]);
}

#[tokio::test]
async fn deletes_exactly_the_row_of_a_binary_key() {
    let _turn = shared_turn().await;
    let Some((table, _cleanup, mut other)) = keyed_by_bytes("key_delete").await else {
        return;
    };
    let mut grid = open(&table).await;
    grid.delete_row(0).unwrap();
    grid.submit().await.unwrap();

    assert_eq!(grid.window().rows, [row(&[SECOND, "b"])]);
    let stored = rows(&mut other, &format!("select label from {table}")).await;
    assert_eq!(stored, [row(&["b"])]);
}

#[tokio::test]
async fn stores_the_bytes_written_not_their_text() {
    let _turn = shared_turn().await;
    let definition = "(id int primary key, short varbinary(8), flags bit(8), \
                      big mediumblob)";
    let Some((table, _cleanup, mut other)) = table("values", definition).await else {
        return;
    };
    run(&mut other, &format!("insert into {table} (id) values (1)")).await;
    let mut grid = open(&table).await;
    grid.edit_cell(0, "short", Some("0x41".into())).unwrap();
    grid.edit_cell(0, "flags", Some("0xA5".into())).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("2".into())),
        ("short".into(), Some("0x".into())),
        ("flags".into(), None),
        ("big".into(), Some("0x00FF275C".into())),
    ])
    .unwrap();
    grid.submit().await.unwrap();

    let sql = format!(
        "select id, length(short), hex(short), flags + 0, hex(big) from {table} order by id"
    );
    let stored = rows(&mut other, &sql).await;
    assert_eq!(stored[0][..4], row(&["1", "1", "41", "165"]));
    assert_eq!(stored[0][4], None);
    let second = [Some("2"), Some("0"), Some(""), None, Some("00FF275C")];
    assert_eq!(stored[1], second.map(|c| c.map(str::to_owned)));
}

#[tokio::test]
async fn edits_and_deletes_exactly_the_row_of_a_bit_key() {
    let _turn = shared_turn().await;
    let definition = "(id bit(64) primary key, label varchar(10))";
    let Some((table, _cleanup, mut other)) = table("bit_key", definition).await else {
        return;
    };
    // Neighbours above 2^53, which a key read as a float would confuse.
    let insert = format!(
        "insert into {table} values (b'0', 'zero'), (0x0020000000000000, 'even'), \
         (0x0020000000000001, 'odd'), (0xFFFFFFFFFFFFFFFF, 'max')"
    );
    run(&mut other, &insert).await;
    let mut grid = open(&table).await;
    grid.edit_cell(2, "label", Some("edited".into())).unwrap();
    grid.delete_row(3).unwrap();
    grid.submit().await.unwrap();

    let sql = format!("select hex(id), label from {table} order by id");
    assert_eq!(
        rows(&mut other, &sql).await,
        [
            row(&["0", "zero"]),
            row(&["20000000000000", "even"]),
            row(&["20000000000001", "edited"]),
        ]
    );
}

#[tokio::test]
async fn a_text_is_found_in_any_column() {
    let _turn = shared_turn().await;
    let columns = "(id int, note varchar(20), raw blob)";
    let Some((table, _cleanup, mut session)) = table("text", columns).await else {
        return;
    };
    run(
        &mut session,
        &format!("insert into {table} {}", full_text::ROWS),
    )
    .await;
    let database = var("DF_TEST_MYSQL_DB", "shop");
    full_text::check(Engine::MySql, &mut session, &database, &table).await;
}

#[tokio::test]
async fn rows_are_ordered_and_filtered_from_the_grid() {
    let _turn = shared_turn().await;
    let Some(mut session) = session().await else {
        return;
    };
    let table = format!("df_clauses_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {table}")]);
    for sql in clauses::script(&table, "`Full Name`") {
        run(&mut session, &sql).await;
    }
    clauses::check(Engine::MySql, open(&table).await).await;
}

#[tokio::test]
async fn foreign_keys_are_followed_from_both_ends() {
    let _turn = shared_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let [parent, child] = ["to", "from"].map(|end| format!("df_rel_{}_{end}", std::process::id()));
    let _cleanup = DropOnExit::new([format!("table {child}"), format!("table {parent}")]);
    for sql in related::script(&parent, &child, ("varbinary(4)", "0x00FF", "0x01")) {
        run(&mut other, &sql).await;
    }
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let open = async || Box::new(session().await.unwrap()) as Box<dyn Session>;
    related::check(Engine::MySql, &database, (&parent, &child), open).await;
}

//! Editing a keyless table of a real SQLite file through the grid, as the case
//! `GRD-007-edit-keyless-sqlite` sets it up.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use crate::{clauses, full_text, related};
use df_core::export::ExportOptions;
use df_core::{CoreError, Format, TableGrid};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, Session, SslMode};
use df_driver_sqlite::{SqliteSession, connect};

pub(crate) async fn session(path: &str) -> SqliteSession {
    let config = ConnectionConfig {
        name: "test".to_owned(),
        engine: Engine::Sqlite,
        host: String::new(),
        host_addr: None,
        port: 0,
        database: path.to_owned(),
        user: None,
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    connect(&config).await.unwrap()
}

async fn rows(session: &mut SqliteSession, sql: &str) -> Vec<Row> {
    match session.execute(sql, 100).await.unwrap() {
        ExecOutcome::Rows(set) => set.rows,
        ExecOutcome::Command { .. } => Vec::new(),
    }
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}

/// An empty database file of this process, and the folder to remove afterwards.
pub(crate) fn database(test: &str) -> (PathBuf, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("grid-sqlite-{test}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.db");
    fs::write(&file, []).unwrap();
    let path = file.to_str().unwrap().to_owned();
    (dir, path)
}

async fn open(path: &str, table: &str) -> TableGrid {
    let session = Box::new(session(path).await);
    TableGrid::open(session, Engine::Sqlite, "main", table, 500)
        .await
        .unwrap()
}

#[tokio::test]
async fn edits_one_of_two_identical_rows_through_its_rowid() {
    let (dir, path) = database("twins");
    let mut other = session(&path).await;
    rows(&mut other, "create table cf_keyless (label text, qty int)").await;
    rows(
        &mut other,
        "insert into cf_keyless values ('dup', 1), ('dup', 1), ('other', 2)",
    )
    .await;

    let mut grid = open(&path, "cf_keyless").await;
    assert_eq!(grid.window().columns.len(), 2);
    grid.edit_cell(0, "qty", Some("99".into())).unwrap();
    let preview = grid.preview();
    assert_eq!(preview.len(), 1);
    assert_eq!(
        preview[0].sql,
        "update main.cf_keyless set qty = ?1 where rowid = ?2 \
         and cast(label as text) is ?3 and cast(qty as text) is ?4"
    );
    grid.take_sent();
    grid.submit().await.unwrap();

    assert!(grid.take_sent().contains(&preview[0].sql));
    assert!(grid.pending().is_empty());
    assert_eq!(grid.window().rows[0], row(&["dup", "99"]));
    // Both values are bound as text; the columns' affinity makes them integers again.
    assert_eq!(
        rows(
            &mut other,
            "select rowid, qty, typeof(qty) from cf_keyless order by rowid"
        )
        .await,
        [
            row(&["1", "99", "integer"]),
            row(&["2", "1", "integer"]),
            row(&["3", "2", "integer"]),
        ]
    );
    drop((grid, other));
    // Leftovers are in the build directory.
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn refuses_to_change_the_row_that_took_a_deleted_rows_place() {
    let (dir, path) = database("reused");
    let mut other = session(&path).await;
    rows(&mut other, "create table t (label text, qty int)").await;
    rows(&mut other, "insert into t values ('read', 1), ('other', 2)").await;
    let mut grid = open(&path, "t").await;
    rows(&mut other, "delete from t where rowid = 1").await;
    let insert = "insert into t (rowid, label, qty) values (1, 'new', 1)";
    rows(&mut other, insert).await;

    grid.edit_cell(0, "qty", Some("99".into())).unwrap();
    let refused = grid.submit().await.unwrap_err();

    assert!(
        matches!(refused, CoreError::RowChanged { rows: 0, .. }),
        "{refused:?}"
    );
    assert_eq!(
        rows(&mut other, "select label, qty from t order by rowid").await,
        [row(&["new", "1"]), row(&["other", "2"])]
    );
    drop((grid, other));
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn finds_a_row_again_whatever_each_value_is() {
    let (dir, path) = database("types");
    let mut other = session(&path).await;
    let create = "create table t (label text, n int, untyped, price decimal(10,2), \
                  ratio real, data blob, quoted text, empty text)";
    rows(&mut other, create).await;
    let insert = "insert into t values ('a', 1, 7, 9.99, 0.1, x'00ff', 'X''41''', null)";
    rows(&mut other, insert).await;
    let mut grid = open(&path, "t").await;

    grid.edit_cell(0, "label", Some("b".into())).unwrap();
    grid.submit().await.unwrap();
    grid.delete_row(0).unwrap();
    grid.submit().await.unwrap();

    assert!(rows(&mut other, "select * from t").await.is_empty());
    drop((grid, other));
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bytes_are_stored_as_a_blob_in_a_blob_column_alone() {
    let (dir, path) = database("blob");
    let mut other = session(&path).await;
    rows(
        &mut other,
        "create table t (id int primary key, data blob, note text)",
    )
    .await;
    rows(&mut other, "insert into t (id) values (1)").await;
    let mut grid = open(&path, "t").await;
    let literal = || Some("X'00FF'".to_owned());

    grid.edit_cell(0, "data", literal()).unwrap();
    grid.edit_cell(0, "note", literal()).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("2".into())),
        ("data".into(), literal()),
    ])
    .unwrap();
    grid.submit().await.unwrap();

    let types = "select typeof(data), hex(data), typeof(note) from t order by id";
    assert_eq!(
        rows(&mut other, types).await,
        [
            row(&["blob", "00FF", "text"]),
            row(&["blob", "00FF", "null"])
        ]
    );
    drop((grid, other));
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_text_is_found_in_any_column() {
    let (dir, path) = database("text");
    let mut session = session(&path).await;
    rows(&mut session, "create table t (id int, note text, raw blob)").await;
    rows(&mut session, &format!("insert into t {}", full_text::ROWS)).await;
    full_text::check(Engine::Sqlite, &mut session, "main", "t").await;
    drop(session);
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn the_rows_a_grid_filters_are_exported_to_a_text() {
    let (dir, path) = database("text-export");
    let mut other = session(&path).await;
    rows(&mut other, "create table t (id int primary key, note text)").await;
    rows(
        &mut other,
        "insert into t values (1, 'a'), (2, null), (3, 'c')",
    )
    .await;
    let mut grid = open(&path, "t").await;
    grid.apply("id > 1", "id desc").await.unwrap();
    let options = |format| ExportOptions {
        format,
        header: true,
    };
    let never = AtomicBool::new(false);

    let csv = grid.export_text(options(Format::Csv), 100, &never).await;
    assert_eq!(csv.unwrap(), ("id,note\n3,c\n2,\n".to_owned(), 2));
    let cut = grid.export_text(options(Format::Csv), 10, &never).await;
    assert!(matches!(cut, Err(CoreError::TooLargeToCopy(_))));
    // The tab still reads.
    assert_eq!(grid.count().await.unwrap(), 2);

    drop((grid, other));
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn rows_are_ordered_and_filtered_from_the_grid() {
    let (dir, path) = database("clauses");
    let mut session = session(&path).await;
    for sql in clauses::script("t", "\"Full Name\"") {
        rows(&mut session, &sql).await;
    }
    clauses::check(Engine::Sqlite, open(&path, "t").await).await;
    drop(session);
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn foreign_keys_are_followed_from_both_ends() {
    let (dir, path) = database("related");
    let mut other = session(&path).await;
    for sql in related::script("\"To\"", "\"From\"", ("text", "'a'", "'b'")) {
        rows(&mut other, &sql).await;
    }
    let open = async || Box::new(session(&path).await) as Box<dyn Session>;
    related::check(Engine::Sqlite, "main", ("To", "From"), open).await;
    drop(other);
    fs::remove_dir_all(dir).unwrap();
}

//! Editing a keyless table of a real SQLite file through the grid, as the case
//! `GRD-007-edit-keyless-sqlite` sets it up.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use df_core::TableGrid;
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, Session, SslMode};
use df_driver_sqlite::{SqliteSession, connect};

async fn session(path: &str) -> SqliteSession {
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

#[tokio::test]
async fn edits_one_of_two_identical_rows_through_its_rowid() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("grid-sqlite-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.db");
    fs::write(&file, []).unwrap();
    let path = file.to_str().unwrap();
    let mut other = session(path).await;
    rows(&mut other, "create table cf_keyless (label text, qty int)").await;
    rows(
        &mut other,
        "insert into cf_keyless values ('dup', 1), ('dup', 1), ('other', 2)",
    )
    .await;

    let session = Box::new(session(path).await);
    let mut grid = TableGrid::open(session, Engine::Sqlite, "main", "cf_keyless", 500)
        .await
        .unwrap();
    assert_eq!(grid.window().columns.len(), 2);
    grid.edit_cell(0, "qty", Some("99".into())).unwrap();
    let preview = grid.preview();
    assert_eq!(preview.len(), 1);
    assert_eq!(
        preview[0].sql,
        "update main.cf_keyless set qty = ?1 where rowid = ?2"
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

//! Editing rows through the grid.

use std::fs;
use std::path::PathBuf;

use df_core::TableGrid;
use df_core::grid::{Staged, cell_file};
use df_driver_api::Engine;

use super::view_ddl::{run, session};
use crate::guard::DropGuard;

#[tokio::test]
async fn cells_take_their_default_and_an_expression() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_set_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.t (id int primary key, qty int default 7, at timestamptz, fresh bool \
         generated always as (at > timestamptz '2020-01-01 00:00+00') stored)",
        "insert into {s}.t values (1, 1, '2000-01-01 00:00+00')",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let mut grid = TableGrid::open(Box::new(s), Engine::Postgres, &schema, "t", 10)
        .await
        .unwrap();
    let now = || Staged::Expression("now()".into());

    grid.edit_cell(0, "qty", Staged::Default).unwrap();
    grid.edit_cell(0, "at", now()).unwrap();
    grid.insert_row(vec![
        ("id".into(), Some("2".to_owned()).into()),
        ("qty".into(), Staged::Default),
        ("at".into(), now()),
    ])
    .unwrap();
    grid.submit().await.unwrap();

    assert!(grid.pending().is_empty());
    let rows = &grid.window().rows;
    assert_eq!(rows.len(), 2);
    for (row, id) in rows.iter().zip(["1", "2"]) {
        let [read_id, qty, _, fresh] = &row[..] else {
            panic!("four columns: {row:?}");
        };
        assert_eq!(read_id.as_deref(), Some(id));
        assert_eq!(qty.as_deref(), Some("7"));
        assert!(
            matches!(fresh.as_deref(), Some("t" | "true")),
            "{row:?} holds the time of the submit"
        );
    }
}

#[tokio::test]
async fn files_are_loaded_into_cells_and_saved_from_them() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_cell_file_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    for ddl in [
        "drop schema if exists {s} cascade",
        "create schema {s}",
        "create table {s}.t (id int primary key, photo bytea, note text)",
        "insert into {s}.t values (1, null, null)",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let mut grid = TableGrid::open(Box::new(s), Engine::Postgres, &schema, "t", 10)
        .await
        .unwrap();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(&schema);
    fs::create_dir_all(&folder).unwrap();
    // Every byte, and both longer than any cell draws.
    let photo: Vec<u8> = (0..=255).cycle().take(200_000).collect();
    let note = "'ñ' \\x41\r\n😀\n".repeat(10_000).into_bytes();
    let files = [(1, "photo", photo), (2, "note", note)];

    for (column, name, content) in &files {
        let (path, type_name) = (folder.join(name), &grid.window().columns[*column].type_name);
        fs::write(&path, content).unwrap();
        let value = cell_file::load(&path, Engine::Postgres, type_name).unwrap();
        grid.edit_cell(0, name, Some(value)).unwrap();
    }
    grid.submit().await.unwrap();

    assert!(grid.pending().is_empty());
    for (column, name, content) in &files {
        let (path, type_name) = (folder.join(name), &grid.window().columns[*column].type_name);
        fs::write(&path, "older").unwrap();
        let value = grid.window().rows[0][*column].as_deref().unwrap();
        cell_file::save(&path, Engine::Postgres, type_name, value).unwrap();
        assert!(
            fs::read(&path).unwrap() == *content,
            "{name} came back changed"
        );
    }
    fs::remove_dir_all(folder).unwrap();
}

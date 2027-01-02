//! Loading a file into a cell and saving a cell to one from the cell menu, against the fake
//! backend.

use std::fs;
use std::path::{Path, PathBuf};

use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::edit_tests::{cell, change, open_on, press, select, staged};
use super::row_tests::page;
use super::set_to_sql_tests::right_click;
use super::tests::{click, sent, shown};
use crate::backend::{BrowseCommand, Edited};
use crate::notifications;

/// An empty folder of this process for `test`.
fn folder(test: &str) -> PathBuf {
    let name = format!("df-app-cell-file-{test}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    fs::create_dir_all(&folder).expect("a writable folder");
    folder
}

fn choose_load(at: &'static str, cx: &mut VisualTestContext) {
    right_click(at, cx);
    click("load-cell", cx);
}

fn answer_load(file: &Path, cx: &mut VisualTestContext) {
    let file = file.to_owned();
    cx.simulate_path_prompt_response(|_| Some(vec![file]));
    cx.run_until_parked();
}

fn save(at: &'static str, file: &Path, cx: &mut VisualTestContext) {
    right_click(at, cx);
    click("save-cell", cx);
    cx.simulate_new_path_selection(|_| Some(file.to_owned()));
    cx.run_until_parked();
}

/// The last notice, and its detail.
fn told(cx: &mut VisualTestContext) -> (String, String) {
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notice = log.read(cx).notices().last().expect("something is told");
        let detail = notice.detail.clone().unwrap_or_default();
        (notice.title.to_string(), detail.to_string())
    })
}

#[gpui_kit::test]
fn a_file_is_staged_as_the_cells_value(cx: &mut TestAppContext) {
    let folder = folder("load");
    let file = folder.join("bytes");
    fs::write(&file, b"\0\xff").expect("a writable folder");
    let mut first = page(0, &[], Vec::new());
    first.window.columns[1].type_name = "bytea".into();
    let (panel, mut commands, cx) = open_on(Engine::Postgres, first, cx);

    choose_load("cell-1-1", cx);
    answer_load(&file, cx);

    let (edit, reply) = staged(&mut commands);
    assert_eq!((edit.row, edit.column.as_str()), (1, "mood"));
    assert_eq!(edit.value, Some("\\x00ff".to_owned()).into());
    reply.send(Ok(Edited::Staged(1))).expect("the grid waits");
    assert_eq!(cell(&panel, 1, 1, cx), "\\x00ff");
    assert!(shown("pending-1-1", cx));
    fs::remove_dir_all(folder).expect("removable");
}

#[gpui_kit::test]
fn a_file_that_is_not_text_is_refused(cx: &mut TestAppContext) {
    let folder = folder("refused");
    let file = folder.join("bytes");
    fs::write(&file, b"\0\xff").expect("a writable folder");
    let first = page(0, &[], Vec::new());
    let (_panel, mut commands, cx) = open_on(Engine::Postgres, first, cx);

    choose_load("cell-0-0", cx);
    answer_load(&file, cx);

    assert!(commands.next().is_none());
    let why = "the file is not UTF-8 text".to_owned();
    assert_eq!(told(cx), ("Load failed".to_owned(), why));
    fs::remove_dir_all(folder).expect("removable");
}

#[gpui_kit::test]
fn a_file_chosen_after_another_change_is_not_staged(cx: &mut TestAppContext) {
    let folder = folder("late");
    let file = folder.join("text");
    fs::write(&file, "late").expect("a writable folder");
    let first = page(0, &[], Vec::new());
    let (panel, mut commands, cx) = open_on(Engine::Postgres, first, cx);

    choose_load("cell-0-0", cx);
    select(&panel, 1, 0, cx);
    change("ben", 1, &mut commands, cx);
    answer_load(&file, cx);

    assert!(commands.next().is_none());
    assert_eq!(told(cx).0, "Load failed");
    fs::remove_dir_all(folder).expect("removable");
}

#[gpui_kit::test]
fn a_cell_is_saved_whole_from_a_table_and_a_result(cx: &mut TestAppContext) {
    let folder = folder("save");
    let file = folder.join("out");
    fs::write(&file, "older").expect("a writable folder");
    let mut first = page(0, &[], Vec::new());
    let long = "line\n".repeat(1_000);
    first.window.rows[0][0] = Some(long.clone());
    first.window.rows[1][0] = None;
    let (panel, _commands, cx) = open_on(Engine::Postgres, first, cx);
    let read = || fs::read(&file).expect("it was written");

    save("cell-0-0", &file, cx);
    assert_eq!(told(cx), ("Saved out".to_owned(), String::new()));
    assert_eq!(read(), long.as_bytes());

    // NULL is no value.
    right_click("cell-1-0", cx);
    click("save-cell", cx);
    assert!(!cx.did_prompt_for_new_path());
    press("escape", cx);

    let result = RowSet {
        columns: vec![Column {
            name: "photo".into(),
            type_name: "bytea".into(),
        }],
        rows: vec![vec![Some("\\x00ff".into())]],
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    right_click("cell-0-0", cx);
    assert!(!shown("load-cell", cx));
    press("escape", cx);
    save("cell-0-0", &file, cx);
    assert_eq!(read(), b"\0\xff");
    fs::remove_dir_all(folder).expect("removable");
}

#[gpui_kit::test]
fn documents_offer_neither(cx: &mut TestAppContext) {
    let first = page(0, &[], Vec::new());
    let (_panel, _commands, cx) = open_on(Engine::MongoDb, first, cx);
    right_click("cell-0-0", cx);
    assert!(shown("value-panel", cx));
    assert!(!shown("load-cell", cx) && !shown("save-cell", cx));
}

#[gpui_kit::test]
fn the_preview_cuts_a_value_as_long_as_a_file(cx: &mut TestAppContext) {
    use df_core::grid::Dml;
    use df_driver_api::Param;

    let first = page(1, &[], Vec::new());
    let (_panel, mut commands, cx) = open_on(Engine::MySql, first, cx);
    click("preview-changes", cx);
    let BrowseCommand::Preview(reply) = sent(&mut commands) else {
        panic!("expected a preview");
    };
    let dml = Dml {
        sql: "update t set a = ?, b = ?".into(),
        params: vec![
            Some(Param::Bytes(vec![0xAB; 5_000])),
            Some(Param::Text("ñ".repeat(5_000))),
        ],
    };
    reply.send(Ok(vec![dml])).expect("the grid waits");

    let text = super::tests::label("statement-0", cx).expect("the statement is shown");
    let (hex, chars) = ("AB".repeat(1_000), "ñ".repeat(500));
    assert!(
        text.ends_with(&format!("-- 0x{hex} …, '{chars}' …")),
        "{text}"
    );
}

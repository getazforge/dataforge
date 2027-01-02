//! A MongoDB collection in the grid, against the fake backend.

use df_core::grid::Window as RowWindow;
use df_driver_api::{Column, Engine, Row};
use gpui_kit::{Focusable, TestAppContext};

use super::changes::Next;
use super::delegate::Status;
use super::edit_tests::{cell, editing, open_on, press, select, staged, submitted};
use super::editor::Field;
use super::tests::{click, shown, table_named};
use crate::backend::{BrowseCommand, Edited, Failure, Page, Submitted};

fn page(columns: &[(&str, &str)], rows: Vec<Row>, first_row: u64, has_more: bool) -> Page {
    let column = |&(name, type_name): &(&str, &str)| Column {
        name: name.into(),
        type_name: type_name.into(),
    };
    RowWindow {
        columns: columns.iter().map(column).collect(),
        rows,
        first_row,
        has_more,
    }
    .into()
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|cell| Some((*cell).to_owned())).collect()
}

/// A document with an array.
fn tagged() -> Page {
    let columns = [("_id", "int"), ("tags", "array")];
    page(&columns, vec![row(&["1", "[\"a\",\"b\"]"])], 0, false)
}

#[gpui_kit::test]
fn an_array_is_edited_on_several_lines_and_staged_on_one(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open_on(Engine::MongoDb, tagged(), cx);
    select(&panel, 0, 1, cx);
    press("enter", cx);
    assert_eq!(
        editing(&panel, cx).as_deref(),
        Some("[\n  \"a\",\n  \"b\"\n]")
    );

    press("secondary-a", cx);
    cx.simulate_input("[\"a\", ");
    click("grid-editor-done", cx);
    assert!(shown("grid-editor", cx), "broken JSON stays to be mended");
    assert!(commands.next().is_none());

    press("secondary-a", cx);
    cx.simulate_input("[\"a\", \"c\"]");
    click("grid-editor-done", cx);
    let (edit, reply) = staged(&mut commands);
    assert_eq!(edit.value.value().as_deref(), Some("[\"a\",\"c\"]"));
    reply.send(Ok(Edited::Staged(1))).expect("the grid waits");
    assert_eq!(cell(&panel, 0, 1, cx), "[\"a\",\"c\"]");
}

#[gpui_kit::test]
fn a_page_with_a_new_field_widens_the_grid(cx: &mut TestAppContext) {
    let first = page(&[("_id", "int")], vec![row(&["1"])], 0, true);
    let (panel, mut commands, cx) = open_on(Engine::MongoDb, first, cx);
    // Reading on is what brings the page.
    while commands.next().is_some() {}
    let read = commands.pages.pop();
    let Some(BrowseCommand::GotoRow(2, reply)) = read else {
        panic!("expected the next page to be read");
    };
    let columns = [("_id", "int"), ("name", "string")];
    let second = page(&columns, vec![row(&["2", "ann"])], 1, false);
    reply.send(Ok(second)).expect("the grid waits");
    assert_eq!(cell(&panel, 1, 1, cx), "ann");

    // The first page was read without the field, so it is read again.
    while commands.next().is_some() {}
    let read = commands.pages.pop();
    let Some(BrowseCommand::GotoRow(1, _)) = read else {
        panic!("expected the first page to be read again");
    };
}

#[gpui_kit::test]
fn a_submit_kept_in_part_shows_what_is_left(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open_on(Engine::MongoDb, tagged(), cx);
    select(&panel, 0, 1, cx);
    press("secondary-alt-n", cx);
    let (_, reply) = staged(&mut commands);
    reply.send(Ok(Edited::Staged(2))).expect("the grid waits");
    cx.run_until_parked();
    click("submit-changes", cx);
    let left = Page {
        pending: 1,
        ..tagged()
    };
    submitted(&mut commands)
        .send(Ok(Submitted::Partly(
            left,
            Failure {
                message: "1 of 2 changes".into(),
                row: None,
            },
        )))
        .expect("the grid waits");
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let delegate = panel.table.read(cx).delegate();
        assert_eq!(delegate.pending, 1);
        assert!(matches!(&delegate.status, Status::Error(error) if error == "1 of 2 changes"));
    });
}

#[gpui_kit::test]
fn an_array_left_open_is_staged_and_a_broken_one_holds_the_rows(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open_on(Engine::MongoDb, tagged(), cx);
    select(&panel, 0, 1, cx);
    press("enter", cx);
    press("secondary-a", cx);
    cx.simulate_input("[\"a\", ");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(shown("grid-editor", cx));
    panel.update(cx, |panel, cx| {
        panel.open_table(table_named("other"), cx);
        panel.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.reload(cx);
            delegate.apply_filter("{}", "", cx);
            delegate.run(Next::Submit(None), cx);
        });
    });
    cx.run_until_parked();
    assert!(commands.next().is_none(), "nothing replaces the rows");
    assert!(shown("switch-question", cx));
    click("switch-cancel", cx);

    let input = panel.read_with(cx, |panel, cx| {
        let editor = panel.table.read(cx).delegate().editor.as_ref();
        match editor.map(|editor| editor.field().clone()) {
            Some(Field::Nested(input)) => input,
            _ => panic!("expected the array to be open"),
        }
    });
    cx.update(|window, cx| input.focus_handle(cx).focus(window, cx));
    press("secondary-a", cx);
    cx.simulate_input("[]");
    cx.update(|window, cx| window.blur(cx));
    let (edit, _) = staged(&mut commands);
    assert_eq!(edit.value.value().as_deref(), Some("[]"));
}

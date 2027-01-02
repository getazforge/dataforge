//! Setting cells to their default or to an SQL expression from the cell menu, against the
//! fake backend.

use df_core::grid::Staged;
use df_driver_api::{Engine, RowSet};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::edit_tests::{cell, open_on, press, select};
use super::row_tests::page;
use super::tests::{Commands, click, enter, label, sent, shown};
use crate::backend::{BrowseCommand, NewRow, PasteAt, PasteRow, Pasted};

pub(super) fn right_click(id: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
}

fn expression(sql: &str) -> Staged {
    Staged::Expression(sql.to_owned())
}

/// The cells of the next change, each by its row in the grid, and has them staged.
fn staged(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<(usize, String, Staged)> {
    let BrowseCommand::Paste(rows, reply) = sent(commands) else {
        panic!("expected cells to be set");
    };
    let pending = page(rows.len(), &[], Vec::new());
    reply
        .send(Ok(Pasted::Staged(Box::new(pending))))
        .expect("the grid waits");
    cx.run_until_parked();
    let cells = |row: PasteRow| {
        let named = move |(column, value)| (row.number, column, value);
        row.cells.into_iter().map(named)
    };
    rows.into_iter().flat_map(cells).collect()
}

/// Opens the dialog from the cell's menu and answers `sql`.
fn set_expression(at: &'static str, sql: &str, cx: &mut VisualTestContext) {
    right_click(at, cx);
    click("set-expression", cx);
    cx.simulate_input(sql);
    enter(cx);
}

fn open(
    engine: Engine,
    inserted: Vec<NewRow>,
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    open_on(engine, page(inserted.len(), &[], inserted), cx)
}

#[gpui_kit::test]
fn the_selected_cells_of_a_column_take_their_default(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(Engine::Postgres, Vec::new(), cx);
    select(&panel, 0, 1, cx);
    press("shift-down", cx);

    right_click("cell-0-1", cx);
    click("set-default", cx);

    let mood = || "mood".to_owned();
    assert_eq!(
        staged(&mut commands, cx),
        [(1, mood(), Staged::Default), (2, mood(), Staged::Default)]
    );
    assert_eq!(cell(&panel, 1, 1, cx), "DEFAULT");
    assert!(shown("pending-0-1", cx));
    assert!(shown("pending-1-1", cx));
}

#[gpui_kit::test]
fn a_cell_outside_the_selection_is_set_alone(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(Engine::Postgres, Vec::new(), cx);
    select(&panel, 0, 1, cx);
    press("shift-down", cx);

    right_click("cell-1-0", cx);
    click("set-default", cx);

    assert_eq!(
        staged(&mut commands, cx),
        [(2, "name".to_owned(), Staged::Default)]
    );
}

#[gpui_kit::test]
fn an_expression_is_staged_as_typed_and_opens_again(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(Engine::Postgres, Vec::new(), cx);

    set_expression("cell-0-0", "upper('a')", cx);

    let name = || "name".to_owned();
    assert_eq!(
        staged(&mut commands, cx),
        [(1, name(), expression("upper('a')"))]
    );
    assert!(!shown("layout-submit", cx));
    assert_eq!(cell(&panel, 0, 0, cx), "upper('a')");
    assert!(shown("pending-0-0", cx));

    // The same one is no change.
    right_click("cell-0-0", cx);
    click("set-expression", cx);
    enter(cx);
    assert!(commands.next().is_none());
    assert!(!shown("layout-submit", cx));

    // A literal of the same text is another value.
    select(&panel, 0, 0, cx);
    press("enter", cx);
    cx.simulate_input("upper('a')");
    enter(cx);
    assert!(matches!(
        sent(&mut commands),
        BrowseCommand::EditCell(edit, _) if edit.value == Some("upper('a')".to_owned()).into()
    ));
}

#[gpui_kit::test]
fn an_empty_expression_is_refused(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(Engine::Postgres, Vec::new(), cx);

    set_expression("cell-0-0", " ", cx);

    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("Write an expression")
    );
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn several_columns_take_neither(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(Engine::Postgres, Vec::new(), cx);
    select(&panel, 0, 0, cx);
    press("shift-right", cx);

    for item in ["set-default", "set-expression"] {
        right_click("cell-0-0", cx);
        click(item, cx);
        assert!(commands.next().is_none());
        assert!(!shown("layout-submit", cx));
        press("escape", cx);
    }
}

#[gpui_kit::test]
fn sqlite_offers_the_default_of_new_rows_alone(cx: &mut TestAppContext) {
    let new = vec![("name".to_owned(), expression("1 + 1"))];
    let (panel, mut commands, cx) = open(Engine::Sqlite, vec![new], cx);
    assert_eq!(cell(&panel, 2, 0, cx), "1 + 1");

    right_click("cell-0-0", cx);
    assert!(shown("set-expression", cx));
    assert!(!shown("set-default", cx));
    press("escape", cx);

    right_click("cell-2-0", cx);
    click("set-default", cx);
    let BrowseCommand::Paste(rows, _) = sent(&mut commands) else {
        panic!("expected the cell to be set");
    };
    assert!(matches!(rows[0].at, PasteAt::New(0)));
    assert_eq!(rows[0].cells, [("name".to_owned(), Staged::Default)]);
}

#[gpui_kit::test]
fn documents_and_results_offer_neither(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(Engine::MongoDb, Vec::new(), cx);
    right_click("cell-0-0", cx);
    assert!(shown("value-panel", cx));
    assert!(!shown("set-expression", cx));
    press("escape", cx);

    let window = page(0, &[], Vec::new()).window;
    let result = RowSet {
        columns: window.columns,
        rows: window.rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| {
        panel.show_result(&result, cx);
    });
    right_click("cell-0-0", cx);
    assert!(!shown("set-expression", cx));
}

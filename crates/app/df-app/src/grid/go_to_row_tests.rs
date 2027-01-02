//! Going to a row by its number, against the fake backend.

use df_core::CoreError;
use df_driver_api::RowSet;
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::commands::{GridCommand, Takes};
use super::edit_tests::{press, select};
use super::navigate_tests::{PageReply, read};
use super::tests::{Commands, click, count, enter, label, open, page, shown};
use crate::backend::Page;

const PROMPT: &str = "layout-submit";

/// Opens the prompt with its shortcut and answers `number`.
fn ask(number: &str, cx: &mut VisualTestContext) {
    press("secondary-g", cx);
    assert!(shown(PROMPT, cx));
    cx.simulate_input(number);
    enter(cx);
}

/// `open`, whose cells have the focus, with the read of the next page still to answer.
fn open_reading(
    cx: &mut TestAppContext,
) -> (
    Entity<GridPanel>,
    Commands,
    PageReply,
    &mut VisualTestContext,
) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    let (_, next_page) = read(&mut commands);
    (panel, commands, next_page, cx)
}

/// `open_reading` with that page, of the row 4 alone, held too.
fn open_read(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (panel, commands, next_page, cx) = open_reading(cx);
    answer(next_page, page_at(3, "4", true), cx);
    (panel, commands, cx)
}

fn page_at(first_row: u64, value: &str, more: bool) -> Page {
    let mut page = page(&[value], more);
    page.window.first_row = first_row;
    page
}

fn answer(reply: PageReply, page: Page, cx: &mut VisualTestContext) {
    reply.send(Ok(page)).expect("the grid waits");
    cx.run_until_parked();
}

fn selection(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> TableSelection {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| panel.table.read(cx).selection())
}

fn enabled(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        Takes::of(window.focused(cx).as_ref(), window, cx).accept(GridCommand::GoToRow)
    })
}

#[gpui_kit::test]
fn a_held_row_is_selected_without_a_read(cx: &mut TestAppContext) {
    let (panel, mut commands, _next_page, cx) = open_reading(cx);

    ask("3", cx);

    assert!(!shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(2, 0));
    assert!(commands.next().is_none() && commands.pages.is_empty());
    // The cells have the keyboard again.
    press("up", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 0));
}

#[gpui_kit::test]
fn a_row_not_read_yet_is_read_before_it_is_selected(cx: &mut TestAppContext) {
    let (panel, mut commands, next_page, cx) = open_reading(cx);

    ask("5000", cx);
    // One read at a time: the one on its way comes first.
    assert!(commands.next().is_none() && commands.pages.is_empty());
    answer(next_page, page_at(3, "4", true), cx);
    let (row, reply) = read(&mut commands);
    assert_eq!(row, 5000);
    assert!(shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
    answer(reply, page_at(4999, "x", true), cx);

    assert!(!shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(4999, 0));
}

#[gpui_kit::test]
fn a_row_past_the_end_is_refused_until_the_rows_are_counted(cx: &mut TestAppContext) {
    let (panel, mut commands, next_page, cx) = open_reading(cx);

    ask("9999", cx);
    answer(next_page, page_at(3, "4", true), cx);
    let (row, reply) = read(&mut commands);
    assert_eq!(row, 9999);
    reply
        .send(Err(CoreError::RowOutOfRange(row)))
        .expect("the grid waits");
    assert_eq!(
        label("layout-error", cx).as_deref(),
        Some("row 9999 is beyond the end of the table")
    );
    // The grid's own line is for its own reads.
    assert_eq!(label("grid-status", cx).as_deref(), Some(""));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
    press("escape", cx);
    assert!(!shown(PROMPT, cx));

    click("count-rows", cx);
    count(&mut commands, 1234);
    // The grid reads on by itself after the refusal.
    let (row, next_page) = read(&mut commands);
    assert_eq!(row, 5);
    ask("9999", cx);
    answer(next_page, page_at(4, "5", true), cx);
    let (row, reply) = read(&mut commands);
    assert_eq!(row, 1234);
    answer(reply, page_at(1233, "last", false), cx);
    assert!(!shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1233, 0));

    // Every row is known now.
    ask("5000", cx);
    assert!(!shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1233, 0));
}

#[gpui_kit::test]
fn what_is_no_row_number_is_refused(cx: &mut TestAppContext) {
    let (panel, mut commands, _next_page, cx) = open_reading(cx);

    for typed in ["0", "-3", "two", ""] {
        ask(typed, cx);
        assert_eq!(
            label("layout-error", cx).as_deref(),
            Some("Enter a row number from 1"),
            "{typed}"
        );
        press("escape", cx);
    }
    assert!(commands.next().is_none() && commands.pages.is_empty());
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
}

#[gpui_kit::test]
fn closing_the_prompt_cancels_the_move(cx: &mut TestAppContext) {
    let (panel, mut commands, next_page, cx) = open_reading(cx);

    ask("5000", cx);
    press("escape", cx);
    assert!(!shown(PROMPT, cx));
    answer(next_page, page_at(3, "4", true), cx);

    assert!(commands.next().is_none());
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
}

#[gpui_kit::test]
fn the_cell_menu_asks_too_but_not_over_a_result(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open_read(cx);
    assert!(enabled(cx));
    let right_click = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.right_click("cell-0-0", cx);
        });
        cx.run_until_parked();
    };

    right_click(cx);
    click("go-to-row", cx);
    cx.simulate_input("2");
    click(PROMPT, cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 0));

    let window = page(&["1"], false).window;
    let result = RowSet {
        columns: window.columns,
        rows: window.rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    select(&panel, 0, 0, cx);
    assert!(!enabled(cx));
    right_click(cx);
    assert!(!shown("go-to-row", cx));
}

#[gpui_kit::test]
fn the_text_view_selects_nothing_out_of_sight(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open_read(cx);
    click("view-as", cx);
    click("view-text", cx);

    ask("2", cx);

    assert!(!shown(PROMPT, cx));
    assert_eq!(selection(&panel, cx), TableSelection::None);
}

//! The other views of the grid's rows, against the fake backend.

use gpui_kit::component::table::{TableDelegate, TableSelection};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{Mode, View};
use crate::backend::{BrowseCommand, Edited, Staging};
use crate::grid::GridPanel;
use crate::grid::edit_tests::{change, editing, open, press, select, staged, value};
use crate::grid::tests::{self, click, enter, label, shown};

fn show(panel: &Entity<GridPanel>, mode: Mode, transposed: bool, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.show_as(mode, transposed, window, cx));
        window.refresh();
    });
    cx.run_until_parked();
}

/// The text of every cell of the view, a line for each of its rows.
fn cells(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Vec<String> {
    fn of<D: TableDelegate>(delegate: &D, cx: &gpui_kit::App) -> Vec<String> {
        let row = |row| {
            let columns = 0..delegate.columns_count(cx);
            let cells: Vec<_> = columns.map(|at| delegate.cell_text(row, at, cx)).collect();
            cells.join(" | ")
        };
        (0..delegate.rows_count(cx)).map(row).collect()
    }
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| match &panel.view {
        View::Table => of(panel.table.read(cx).delegate(), cx),
        View::Transposed(view) => of(view.table.read(cx).delegate(), cx),
        View::Tree(view) => of(view.table.read(cx).delegate(), cx),
        View::Text(text) => text.text(cx).lines().map(str::to_owned).collect(),
    })
}

fn selection(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> TableSelection {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| panel.table.read(cx).selection())
}

#[gpui_kit::test]
fn every_view_shows_the_rows_and_their_changes_without_reading_them_again(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    change("amy", 1, &mut commands, cx);

    show(&panel, Mode::Table, true, cx);
    assert_eq!(cells(&panel, cx), ["name | amy | bob", "mood | sad | ok"]);
    assert!(shown("pending-0-0", cx));
    show(&panel, Mode::Tree, false, cx);
    let lines = ["1 | name: amy, mood: sad", "2 | name: bob, mood: ok"];
    assert_eq!(cells(&panel, cx), lines);
    show(&panel, Mode::Text, false, cx);
    assert_eq!(cells(&panel, cx), ["name,mood", "amy,sad", "bob,ok"]);
    show(&panel, Mode::Text, true, cx);
    assert_eq!(cells(&panel, cx), ["name,amy,bob", "mood,sad,ok"]);
    show(&panel, Mode::Table, false, cx);
    assert_eq!(cells(&panel, cx), ["amy | sad", "bob | ok"]);

    assert!(commands.next().is_none());
    assert!(commands.pages.is_empty());
}

#[gpui_kit::test]
fn the_menu_changes_the_view(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);

    click("view-as", cx);
    click("view-transpose", cx);
    assert_eq!(cells(&panel, cx), ["name | ann | bob", "mood | sad | ok"]);

    click("view-as", cx);
    click("view-text", cx);
    assert_eq!(cells(&panel, cx), ["name,ann,bob", "mood,sad,ok"]);
}

#[gpui_kit::test]
fn a_transposed_cell_stages_the_same_change(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    show(&panel, Mode::Table, true, cx);

    // Down goes to the next column of the same row, and right to the next row.
    press("down", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 1));
    press("up", cx);
    press("right", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 0));
    press("enter", cx);
    assert_eq!(editing(&panel, cx).as_deref(), Some("bob"));
    cx.simulate_input("bill");
    enter(cx);

    let (edit, reply) = staged(&mut commands);
    assert_eq!((edit.row, edit.column.as_str()), (1, "name"));
    assert_eq!(edit.value, value("bill").into());
    reply.send(Ok(Edited::Staged(1))).expect("waits");
    assert_eq!(cells(&panel, cx), ["name | ann | bill", "mood | sad | ok"]);
    // The keyboard stays in the view.
    press("left", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
}

#[gpui_kit::test]
fn a_transposed_range_grows_the_way_the_arrow_points(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    show(&panel, Mode::Table, true, cx);

    press("shift-right", cx);
    press("shift-down", cx);

    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 1));
    let summary = panel.read_with(cx, |panel, _| panel.selection_summary().cloned());
    assert_eq!(summary.map(|summary| summary.cells), Some(4));
}

#[gpui_kit::test]
fn a_transposed_heading_selects_its_row_or_its_column(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    show(&panel, Mode::Table, true, cx);
    let select_there = |selection, cx: &mut VisualTestContext| {
        panel.update(cx, |panel, cx| {
            let View::Transposed(view) = &panel.view else {
                panic!("expected the grid on its side");
            };
            view.table
                .update(cx, |state, cx| state.set_selection(selection, cx));
        });
    };

    select_there(TableSelection::Cell(1, 0), cx);
    assert_eq!(selection(&panel, cx), TableSelection::Column(1));
    select_there(TableSelection::Column(2), cx);
    assert_eq!(selection(&panel, cx), TableSelection::Row(1));

    click("delete-row", cx);
    let Some(BrowseCommand::Stage(Staging::Delete(row), _)) = commands.next() else {
        panic!("expected a deletion");
    };
    assert_eq!(row.row, 1);
}

#[gpui_kit::test]
fn a_tree_row_expands_into_cells_that_are_edited(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    show(&panel, Mode::Tree, false, cx);

    press("down", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Row(0));
    press("right", cx);
    let row = "1 | name: ann, mood: sad";
    let next = "2 | name: bob, mood: ok";
    assert_eq!(cells(&panel, cx), [row, "name | ann", "mood | sad", next]);
    press("down", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 0));
    press("enter", cx);
    cx.simulate_input("amy");
    enter(cx);
    let (edit, reply) = staged(&mut commands);
    assert_eq!((edit.row, edit.column.as_str()), (0, "name"));
    reply.send(Ok(Edited::Staged(1))).expect("waits");
    assert!(shown("pending-0-0", cx));

    // Once collapsed the cell is out of sight, and so of reach.
    press("left", cx);
    assert_eq!(cells(&panel, cx), ["1 | name: amy, mood: sad", next]);
    press("enter", cx);
    press("secondary-alt-n", cx);
    assert_eq!(editing(&panel, cx), None);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn the_text_leaves_no_row_selected_out_of_sight(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 1, 0, cx);

    show(&panel, Mode::Text, false, cx);

    assert_eq!(selection(&panel, cx), TableSelection::None);
    press("secondary-y", cx);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn a_view_reads_the_next_page_and_shows_it(cx: &mut TestAppContext) {
    for mode in [Mode::Table, Mode::Tree] {
        let (panel, mut commands, cx) = tests::open(cx);
        // The grid's own table asked first; its answer comes to the view.
        show(&panel, mode, true, cx);
        assert!(commands.next().is_none());
        let Some(BrowseCommand::GotoRow(row, reply)) = commands.pages.pop() else {
            panic!("expected a page read");
        };
        assert_eq!(row, 4);
        let mut page = tests::page(&["4", "5"], false);
        page.window.first_row = 3;
        reply.send(Ok(page)).expect("the grid waits");

        let expected = match mode {
            Mode::Tree => vec![
                "1 | id: 1",
                "2 | id: 2",
                "3 | id: 3",
                "4 | id: 4",
                "5 | id: 5",
            ],
            _ => vec!["id | 1 | 2 | 3 | 4 | 5"],
        };
        assert_eq!(cells(&panel, cx), expected);
        assert_eq!(label("grid-rows", cx).as_deref(), Some("1–5 of 5"));
    }
}

#[gpui_kit::test]
fn another_table_opens_in_the_same_view(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    show(&panel, Mode::Table, true, cx);

    panel.update(cx, |panel, cx| {
        panel.open_table(tests::table_named("u"), cx);
    });
    let BrowseCommand::OpenTable(_, _, reply) = tests::sent(&mut commands) else {
        panic!("expected the table to be opened");
    };
    reply
        .send(Ok(tests::page(&["7", "8", "9"], false)))
        .expect("the grid waits");

    assert_eq!(cells(&panel, cx), ["id | 7 | 8 | 9"]);
}

//! What the rest of the grid does with columns that were moved or hidden: the selection,
//! edits, copies and keys.

use gpui_kit::TestAppContext;
use gpui_kit::component::table::TableSelection;

use super::copy_tests::{clipboard, copy, select};
use super::layout_tests::{choose, columns, drag_header, open, press, selection};
use super::tests::{Commands, sent, shown};
use crate::backend::{BrowseCommand, CellEdit, Edited, Staging};

fn staged(commands: &mut Commands) -> CellEdit {
    let BrowseCommand::EditCell(edit, reply) = sent(commands) else {
        panic!("expected an edit");
    };
    reply.send(Ok(Edited::Staged(1))).expect("the grid waits");
    edit
}

#[gpui_kit::test]
fn a_dragged_header_takes_its_cells_and_the_selection_along(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(1, 0), cx);

    drag_header("column-0", "column-2", cx);
    assert_eq!(columns(&panel, cx), "b c a d");
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 2));
    assert_eq!(copy(cx), "a2");

    drag_header("column-3", "column-0", cx);
    assert_eq!(columns(&panel, cx), "d b c a");
    assert_eq!(copy(cx), "a2");
}

#[gpui_kit::test]
fn an_edit_of_a_moved_column_is_of_that_column(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    choose("column-1", "hide-column", cx);
    drag_header("column-0", "column-1", cx);
    assert_eq!(columns(&panel, cx), "c a d");

    select(&panel, TableSelection::Cell(1, 0), cx);
    press("enter", cx);
    cx.simulate_input("new");
    // Tab goes on to the column shown next.
    press("tab", cx);

    let edit = staged(&mut commands);
    assert_eq!((edit.row, edit.column.as_str()), (1, "c"));
    assert_eq!(edit.value.value().as_deref(), Some("new"));
    let row = ["a2", "b2", "c2", "d2"].map(|value| Some(value.to_owned()));
    assert_eq!(edit.shown, row, "the row is as the server holds it");
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 1));
    assert!(shown("pending-1-2", cx));

    press("left", cx);
    assert_eq!(copy(cx), "new");
    press("secondary-alt-z", cx);
    let BrowseCommand::Stage(Staging::Revert { column, .. }, _) = sent(&mut commands) else {
        panic!("expected a revert");
    };
    assert_eq!(column.as_deref(), Some("c"));
}

#[gpui_kit::test]
fn null_goes_to_the_column_shown(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    choose("column-0", "hide-column", cx);
    select(&panel, TableSelection::Cell(0, 1), cx);

    press("secondary-alt-n", cx);

    let edit = staged(&mut commands);
    assert_eq!((edit.column.as_str(), edit.value), ("c", None.into()));
}

#[gpui_kit::test]
fn copies_are_of_the_columns_shown_in_their_order(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    choose("column-1", "hide-column", cx);
    drag_header("column-2", "column-0", cx);
    assert_eq!(columns(&panel, cx), "d a c");

    select(&panel, TableSelection::Row(0), cx);
    assert_eq!(copy(cx), "d\ta\tc\nd1\ta1\tc1\n");
    select(&panel, TableSelection::Column(0), cx);
    assert_eq!(copy(cx), "d1\nd2\n");
    select(&panel, TableSelection::Cell(0, 1), cx);
    press("shift-right shift-down", cx);
    assert_eq!(copy(cx), "a\tc\na1\tc1\na2\tc2\n");
    // There is no fourth column to go to.
    press("shift-right", cx);
    assert_eq!(copy(cx), "a\tc\na1\tc1\na2\tc2\n");

    choose("column-0", "copy-column", cx);
    assert_eq!(clipboard(cx), "d1\nd2\n");
    choose("column-2", "copy-in-list", cx);
    assert_eq!(clipboard(cx), "('c1', 'c2')");
    choose("column-2", "copy-column-name", cx);
    assert_eq!(clipboard(cx), "c");
}

#[gpui_kit::test]
fn the_keys_go_over_a_hidden_column(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    choose("column-1", "hide-column", cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    press("right", cx);
    assert_eq!(copy(cx), "c1");
    press("end", cx);
    assert_eq!(copy(cx), "d1");
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 2));
}

#[gpui_kit::test]
fn a_hidden_column_takes_its_selection_and_the_range_with_it(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, TableSelection::Column(1), cx);
    choose("column-1", "hide-column", cx);
    assert_eq!(selection(&panel, cx), TableSelection::None);

    select(&panel, TableSelection::Cell(0, 0), cx);
    press("shift-right", cx);
    assert!(panel.read_with(cx, |panel, _| panel.selection_summary().is_some()));
    choose("column-2", "hide-column", cx);
    assert!(panel.read_with(cx, |panel, _| panel.selection_summary().is_none()));
}

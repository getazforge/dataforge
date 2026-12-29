//! Laying the columns out by hand, and what the rest of the grid does with columns that
//! are not where the server has them.

use df_core::grid::Window as RowWindow;
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::component::WindowExt;
use gpui_kit::component::table::{TableDelegate, TableSelection};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::GridPanel;
use super::copy_tests::{build, clipboard, copy, select};
use super::tests::{Commands, click, enter, label, sent, shown};
use crate::backend::{Backend, BrowseCommand, CellEdit, Edited, Page, Staging};

/// Two rows of the columns `names`: `a1`, `b1`… and `a2`, `b2`…
pub(super) fn set(names: &[&str]) -> RowSet {
    let column = |name: &&str| Column {
        name: (*name).into(),
        type_name: "text".into(),
    };
    let row = |row: usize| names.iter().map(|n| Some(format!("{n}{row}"))).collect();
    RowSet {
        columns: names.iter().map(column).collect(),
        rows: vec![row(1), row(2)],
        has_more: false,
    }
}

pub(super) fn page(names: &[&str]) -> Page {
    let set = set(names);
    RowWindow {
        columns: set.columns,
        rows: set.rows,
        first_row: 0,
        has_more: false,
    }
    .into()
}

/// A grid showing the table `s.t` with the columns `a` to `d`.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (backend, received) = Backend::fake();
    let mut commands = Commands {
        received,
        pages: Vec::new(),
    };
    let (panel, cx) = build(backend, Engine::Postgres, cx);
    show_table("t", &["a", "b", "c", "d"], &panel, &mut commands, cx);
    (panel, commands, cx)
}

pub(super) fn show_table(
    table: &str,
    names: &[&str],
    panel: &Entity<GridPanel>,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    panel.update(cx, |panel, cx| panel.open_table("s", table, cx));
    let BrowseCommand::OpenTable(_, _, reply) = sent(commands) else {
        panic!("expected the table to be opened");
    };
    reply.send(Ok(page(names))).expect("the grid waits");
    cx.run_until_parked();
}

/// The names in the header and the first row's values, which are to go together.
pub(super) fn columns(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    let names = panel.read_with(cx, |panel, cx| {
        let (names, rows) = panel.table.read(cx).dump_range(0..1, cx);
        let values: Vec<_> = names.iter().map(|name| format!("{name}1")).collect();
        assert_eq!(rows, [values]);
        names.join(" ")
    });
    // The table keeps the headers' names on its own.
    cx.update(|window, cx| {
        window.render_frame(cx);
        for (position, name) in names.split(' ').enumerate() {
            if let Some(header) = window.try_find(("col-header", position)) {
                assert_eq!(header.label(), Some(name));
            }
        }
    });
    names
}

pub(super) fn width(panel: &Entity<GridPanel>, position: usize, cx: &mut VisualTestContext) -> f32 {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let state = panel.table.read(cx);
        let width = state.col_width(position).expect("the column is shown");
        assert_eq!(state.delegate().column(position, cx).width, width);
        width.into()
    })
}

fn bounds(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
}

pub(super) fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    // The first move starts the drag, and the second is seen by what it is over.
    for at in [from + point(px(6.), px(0.)), to, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    }
}

pub(super) fn release(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

/// Drags the header of one column over the far half of another's.
pub(super) fn drag_header(from: &'static str, to: &'static str, cx: &mut VisualTestContext) {
    let (from, to) = (bounds(from, cx), bounds(to, cx));
    let edge = if from.left() < to.left() {
        to.right() - px(12.)
    } else {
        to.left() + px(4.)
    };
    let to = point(edge, to.center().y);
    drag(from.center(), to, cx);
    release(to, cx);
}

/// Drags the separator after a column `by` pixels.
pub(super) fn drag_separator(position: usize, by: f32, cx: &mut VisualTestContext) {
    let from = separator(position, cx);
    let to = from + point(px(by), px(0.));
    drag(from, to, cx);
    release(to, cx);
}

pub(super) fn separator(position: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    let header = bounds(("col-header", position), cx);
    point(header.right() - px(1.), header.center().y)
}

/// Chooses an item of a header's menu.
pub(super) fn choose(header: &'static str, item: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(header, cx);
    });
    click(item, cx);
}

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn selection(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> TableSelection {
    panel.read_with(cx, |panel, cx| panel.table.read(cx).selection())
}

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
    assert_eq!(edit.value.as_deref(), Some("new"));
    let row = ["a2", "b2", "c2", "d2"].map(|value| Some(value.to_owned()));
    assert_eq!(edit.shown, row, "the row is as the server holds it");
    assert_eq!(selection(&panel, cx), TableSelection::Cell(1, 1));
    assert!(shown("pending-1-2", cx));

    press("left", cx);
    assert_eq!(copy(cx), "new");
    press("ctrl-alt-z", cx);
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

    press("ctrl-alt-n", cx);

    let edit = staged(&mut commands);
    assert_eq!((edit.column.as_str(), edit.value), ("c", None));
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

#[gpui_kit::test]
fn a_pinned_column_stays_in_sight(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    cx.simulate_resize(size(px(300.), px(400.)));

    choose("column-1", "pin-column", cx);
    assert_eq!(columns(&panel, cx), "b a c d");
    let (pinned, other) = (bounds("cell-0-0", cx), bounds("cell-0-1", cx));
    panel.update(cx, |panel, cx| {
        panel
            .table
            .update(cx, |state, cx| state.scroll_to_col(3, cx));
    });

    assert_eq!(bounds("cell-0-0", cx), pinned);
    assert_eq!(bounds("column-0", cx).left(), pinned.left());
    assert!(!shown("cell-0-1", cx) || bounds("cell-0-1", cx).left() < other.left());

    choose("column-0", "pin-column", cx);
    assert_eq!(columns(&panel, cx), "a b c d");
}

#[gpui_kit::test]
fn a_column_is_not_dragged_among_the_pinned_ones(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    choose("column-0", "pin-column", cx);

    drag_header("column-2", "column-0", cx);

    assert_eq!(columns(&panel, cx), "a b c d");
}

#[gpui_kit::test]
fn the_menu_selects_a_column_and_leaves_one_at_least(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    choose("column-2", "select-column", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Column(2));
    // The focus is in the grid, so the keys act on what was selected.
    assert_eq!(copy(cx), "c1\nc2\n");

    choose("column-2", "hide-others", cx);
    assert_eq!(columns(&panel, cx), "c");
    assert_eq!(selection(&panel, cx), TableSelection::Column(0));
    choose("column-0", "hide-column", cx);
    assert_eq!(columns(&panel, cx), "c");

    press("escape", cx);
    choose("column-0", "reset-columns", cx);
    assert_eq!(columns(&panel, cx), "a b c d");
}

#[gpui_kit::test]
fn the_list_shows_and_hides_columns_and_stays_open(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    press("ctrl-f12", cx);
    assert_eq!(
        label("columns-visible", cx).as_deref(),
        Some("4 of 4 visible")
    );
    cx.simulate_input("c");
    enter(cx);
    assert_eq!(
        label("columns-visible", cx).as_deref(),
        Some("3 of 4 visible")
    );
    assert_eq!(columns(&panel, cx), "a b d");
    enter(cx);
    assert_eq!(columns(&panel, cx), "a b c d");
    enter(cx);

    click("show-all-columns", cx);
    assert_eq!(columns(&panel, cx), "a b c d");

    press("escape", cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(copy(cx), "a1", "the focus is back in the grid");
}

#[gpui_kit::test]
fn the_list_keeps_the_last_column_and_resets(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    choose("column-1", "hide-others", cx);

    click("columns", cx);
    press("down enter", cx);
    assert!(columns(&panel, cx).contains('b'));
    click("reset-all-columns", cx);

    assert_eq!(columns(&panel, cx), "a b c d");
}

#[gpui_kit::test]
fn a_dragged_separator_resizes_and_a_double_click_fits(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    let before = width(&panel, 1, cx);

    drag_separator(1, 60., cx);
    assert_eq!(width(&panel, 1, cx), before + 60.);
    assert_eq!(width(&panel, 0, cx), before);

    let at = separator(1, cx);
    for click_count in [1, 2] {
        cx.simulate_event(gpui_kit::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui_kit::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
    // The name with its icon and the values are narrow, whatever the least width was.
    let fitted = width(&panel, 1, cx);
    assert!(fitted < before, "{fitted}");
}

#[gpui_kit::test]
fn a_column_alone_keeps_the_width_it_is_dragged_to(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    choose("column-0", "hide-others", cx);
    let before = width(&panel, 0, cx);

    drag_separator(0, 40., cx);
    refilter(&["a", "b", "c", "d"], &mut commands, cx);

    assert_eq!(columns(&panel, cx), "a");
    assert_eq!(width(&panel, 0, cx), before + 40.);
}

#[gpui_kit::test]
fn the_columns_fit_the_window_and_keep_the_pinned_ones(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    cx.simulate_resize(size(px(900.), px(400.)));
    choose("column-3", "pin-column", cx);

    choose("column-0", "fit-columns", cx);

    let total: f32 = (0..4).map(|position| width(&panel, position, cx)).sum();
    let last = bounds("column-3", cx).right();
    assert!(total > 700., "{total}");
    assert!(last <= px(900.) && last > px(870.), "{last}");
    assert_eq!(columns(&panel, cx), "d a b c");
}

/// Applies the empty filter, answered with rows of `names`.
pub(super) fn refilter(names: &[&str], commands: &mut Commands, cx: &mut VisualTestContext) {
    click("grid-where", cx);
    enter(cx);
    let BrowseCommand::ApplyFilter(_, _, reply) = sent(commands) else {
        panic!("expected the filter to be applied");
    };
    reply.send(Ok(page(names))).expect("the grid waits");
    cx.run_until_parked();
}

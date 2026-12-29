//! Copying a column of a table grid and of a console's result grid, from its header's menu.

use std::time::Duration;

use df_core::grid::Window;
use df_driver_api::Engine;
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};

use super::GridPanel;
use super::copy_tests::{build, clipboard, copy, pick, rows, select, table, table_of};
use super::tests::{click, enter};
use crate::backend::{Backend, BrowseCommand, Command, Edited, Page};

/// Rows `first` and `first + 1` of a longer table.
fn page(first: u64, has_more: bool) -> Page {
    let set = rows();
    Window {
        columns: set.columns,
        rows: set.rows,
        first_row: first,
        has_more,
    }
    .into()
}

fn hold(panel: &Entity<GridPanel>, page: Page, cx: &mut VisualTestContext) {
    panel.update(cx, |panel, cx| {
        panel.table.update(cx, |state, cx| {
            state.delegate_mut().hold_page(page);
            state.refresh(cx);
        });
    });
    cx.run_until_parked();
}

/// Neither the chord nor the header's menu copies anything.
fn assert_copies_nothing(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) {
    select(panel, TableSelection::Column(0), cx);
    assert_eq!(copy(cx), "before");
    for item in ["copy-column", "copy-in-list"] {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.right_click("column-0", cx);
        });
        click(item, cx);
        assert_eq!(clipboard(cx), "before");
        cx.simulate_keystrokes("escape");
    }
}

#[gpui_kit::test]
fn a_column_of_a_result_copies_one_value_per_line(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, Engine::Postgres, cx);
    panel.update(cx, |panel, cx| panel.show_result(&rows(), cx));
    cx.run_until_parked();

    select(&panel, TableSelection::Column(1), cx);
    assert_eq!(copy(cx), "say \"hi\", ñ\n\n");
    assert_eq!(pick("column-0", 0, cx), "1\n2\n");
    assert_eq!(pick("column-0", 1, cx), "('1', '2')");
    assert_eq!(pick("column-1", 1, cx), "('say \"hi\", ñ')");
}

#[gpui_kit::test]
fn a_column_of_a_table_held_whole_is_copied(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    select(&panel, TableSelection::None, cx);

    // A click on the header selects the column.
    click("column-0", cx);
    assert_eq!(copy(cx), "1\n2\n");
    assert_eq!(pick("column-1", 0, cx), "say \"hi\", ñ\n\n");
}

#[gpui_kit::test]
fn a_column_copies_its_pending_edit(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = table(cx);
    select(&panel, TableSelection::Cell(1, 1), cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("amy");
    enter(cx);
    let Ok(Command::Browse(BrowseCommand::EditCell(_, reply))) = commands.try_recv() else {
        panic!("expected an edit");
    };
    reply.send(Ok(Edited::Staged(1))).expect("the grid waits");
    cx.run_until_parked();

    select(&panel, TableSelection::Column(1), cx);
    assert_eq!(copy(cx), "say \"hi\", ñ\namy\n");
    assert_eq!(pick("column-1", 1, cx), "('say \"hi\", ñ', 'amy')");
}

#[gpui_kit::test]
fn an_in_list_is_written_for_the_grids_engine(cx: &mut TestAppContext) {
    let (_panel, _commands, cx) = table_of(Engine::SqlServer, cx);

    assert_eq!(pick("column-1", 1, cx), "(N'say \"hi\", ñ')");
}

#[gpui_kit::test]
fn a_table_with_more_rows_than_read_copies_no_column(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    hold(&panel, page(2, true), cx);

    assert_copies_nothing(&panel, cx);
}

#[gpui_kit::test]
fn a_table_that_dropped_rows_copies_no_column(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = table(cx);
    // Two rows a page: with these the table ends, and one window too many was read.
    for first in [2, 4, 6, 8, 10] {
        hold(&panel, page(first, true), cx);
    }
    hold(&panel, page(12, false), cx);

    assert_copies_nothing(&panel, cx);
}

/// Moves the mouse over the first header, `by` pixels from its left, and waits there.
fn rest_on_header(by: f32, cx: &mut VisualTestContext) -> bool {
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        let bounds = window.find("column-0").bounds();
        point(bounds.left() + px(by), bounds.center().y)
    });
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("column-type").is_some()
    })
}

#[gpui_kit::test]
fn a_header_s_type_stays_away_from_its_menu(cx: &mut TestAppContext) {
    let (_panel, _commands, cx) = table(cx);
    assert!(rest_on_header(10., cx));

    cx.update(|window, cx| window.right_click("column-0", cx));
    cx.run_until_parked();
    assert!(!rest_on_header(4., cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(rest_on_header(12., cx));
}

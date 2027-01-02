//! The record beside the grid, against the fake backend.

use df_driver_api::RowSet;
use gpui_kit::component::table::TableSelection;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::edit_tests::{editing, open, page, press, select, staged, value};
use super::tests::{click, enter, label, shown};
use crate::backend::Edited;

const TOGGLE: &str = "secondary-shift-enter";

fn field(position: usize, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.render_frame(cx);
        window
            .try_find(("record-field", position))?
            .label()
            .map(str::to_owned)
    })
}

fn click_field(position: usize, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.render_frame(cx);
        window.click(("record-field", position), cx);
    });
    cx.run_until_parked();
}

fn selection(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> TableSelection {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| panel.table.read(cx).selection())
}

#[gpui_kit::test]
fn the_shortcut_shows_the_selected_row_and_puts_it_away(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, 1, 0, cx);

    press(TOGGLE, cx);
    assert_eq!(label("record-row", cx).as_deref(), Some("Row 2"));
    assert_eq!(field(0, cx).as_deref(), Some("name: bob"));
    assert_eq!(field(1, cx).as_deref(), Some("mood: ok"));

    press(TOGGLE, cx);
    assert!(!shown("record", cx));
    // The grid has the keyboard again.
    press("enter", cx);
    assert_eq!(editing(&panel, cx).as_deref(), Some("bob"));
}

#[gpui_kit::test]
fn a_field_stages_the_change_its_cell_would(cx: &mut TestAppContext) {
    let staged_by = |in_record: bool, cx: &mut TestAppContext| {
        let (panel, mut commands, cx) = open(cx);
        select(&panel, 0, 0, cx);
        if in_record {
            press(TOGGLE, cx);
            click_field(0, cx);
        } else {
            press("enter", cx);
        }
        assert_eq!(editing(&panel, cx).as_deref(), Some("ann"));
        cx.simulate_input("amy");
        enter(cx);
        let (edit, reply) = staged(&mut commands);
        reply.send(Ok(Edited::Staged(1))).expect("waits");
        if in_record {
            assert_eq!(field(0, cx).as_deref(), Some("name: amy"));
        }
        assert_eq!(super::edit_tests::cell(&panel, 0, 0, cx), "amy");
        assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
        (edit.row, edit.column, edit.value, edit.shown)
    };

    let by_cell = staged_by(false, cx);
    assert_eq!(by_cell.2, value("amy").into());
    assert_eq!(staged_by(true, cx), by_cell);
}

#[gpui_kit::test]
fn tab_goes_on_to_the_next_field_once_the_change_is_staged(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    press(TOGGLE, cx);

    press("enter", cx);
    cx.simulate_input("amy");
    press("tab", cx);
    assert!(!shown("grid-editor", cx));
    let (_, reply) = staged(&mut commands);
    reply.send(Ok(Edited::Staged(1))).expect("waits");

    // The moods are a list.
    assert!(shown("grid-editor", cx));
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 1));
}

#[gpui_kit::test]
fn clicking_another_field_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    press(TOGGLE, cx);
    click_field(0, cx);
    cx.simulate_input("amy");

    click_field(1, cx);

    let (edit, reply) = staged(&mut commands);
    assert_eq!(edit.value, value("amy").into());
    reply.send(Ok(Edited::Staged(1))).expect("waits");
    assert!(shown("grid-editor", cx));
}

#[gpui_kit::test]
fn the_buttons_and_the_arrows_go_through_the_rows(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);

    // With nothing selected it starts at the first row on screen.
    click("record-view", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Row(0));
    click("record-next", cx);
    assert_eq!(field(0, cx).as_deref(), Some("name: bob"));
    // There is no third.
    press("right", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Row(1));

    press("down", cx);
    press("down", cx);
    press("left", cx);
    assert_eq!(selection(&panel, cx), TableSelection::Cell(0, 1));
    assert_eq!(field(0, cx).as_deref(), Some("name: ann"));
    press("escape", cx);
    assert!(!shown("record", cx));
}

#[gpui_kit::test]
fn a_shortcut_sets_the_selected_field_to_null(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 1, 0, cx);
    press(TOGGLE, cx);

    press("secondary-alt-n", cx);

    let (edit, _reply) = staged(&mut commands);
    assert_eq!(
        (edit.row, edit.column.as_str(), edit.value),
        (1, "name", None.into())
    );
}

#[gpui_kit::test]
fn the_record_has_the_columns_shown_in_their_order(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    press(TOGGLE, cx);

    panel.update(cx, |panel, cx| {
        panel.table.update(cx, |state, cx| {
            super::layout::lay_out(state, |layout| layout.move_to(0, 1), cx);
        });
    });
    assert_eq!(field(0, cx).as_deref(), Some("mood: sad"));
    assert_eq!(field(1, cx).as_deref(), Some("name: ann"));

    panel.update(cx, |panel, cx| {
        panel.table.update(cx, |state, cx| {
            super::layout::lay_out(state, |layout| layout.set_hidden(1, true), cx);
        });
    });
    assert_eq!(field(0, cx).as_deref(), Some("name: ann"));
    assert_eq!(field(1, cx), None);
}

#[gpui_kit::test]
fn a_consoles_result_is_read_and_not_edited(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let window = page(&[], 0).window;
    let result = RowSet {
        columns: window.columns,
        rows: window.rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    select(&panel, 1, 0, cx);

    press(TOGGLE, cx);
    click_field(0, cx);

    assert_eq!(field(0, cx).as_deref(), Some("name: bob"));
    assert_eq!(editing(&panel, cx), None);
    assert!(commands.next().is_none());
}

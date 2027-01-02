//! Ordering by the headers and filtering by the cells, which write into the fields.

use df_core::CoreError;
use df_core::grid::Window as RowWindow;
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::GridPanel;
use super::edit_tests::{change, open_on, press, select};
use super::tests::{Commands, click, enter, label, sent, shown, type_into, typed};
use crate::backend::{BrowseCommand, Page};

const LAST: &str = "O'Brien";

/// `(id, Full Name, sold, body)` with a row of values and one of NULLs.
fn page() -> Page {
    let column = |(name, type_name): (&str, &str)| Column {
        name: name.into(),
        type_name: type_name.into(),
    };
    let columns = [
        ("id", "int4"),
        ("Full Name", "text"),
        ("sold", "date"),
        ("body", "jsonb"),
    ];
    let row = ["7", LAST, "2025-01-02", "{}"].map(|value| Some(value.to_owned()));
    RowWindow {
        columns: columns.into_iter().map(column).collect(),
        rows: vec![row.to_vec(), vec![Some("8".into()), None, None, None]],
        first_row: 0,
        has_more: false,
    }
    .into()
}

fn open(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    open_on(Engine::Postgres, page(), cx)
}

/// Answers the filter the grid asked for, and returns it.
fn applied(commands: &mut Commands, cx: &mut VisualTestContext) -> (String, String) {
    cx.run_until_parked();
    let BrowseCommand::ApplyFilter(filter, order, reply) = sent(commands) else {
        panic!("expected the filter to be applied");
    };
    reply.send(Ok(page())).expect("the grid waits");
    cx.run_until_parked();
    (filter, order)
}

fn click_with(id: &'static str, modifiers: Modifiers, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    });
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

fn right_click(id: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
}

/// Opens the last submenu but `above`, from the end of the open menu.
fn submenu(above: usize, cx: &mut VisualTestContext) {
    for _ in 0..=above {
        press("up", cx);
    }
    press("right", cx);
}

/// Filters by the cell with the entry `item`.
fn filter_by(cell: &'static str, item: &'static str, cx: &mut VisualTestContext) {
    right_click(cell, cx);
    submenu(0, cx);
    click(item, cx);
}

#[gpui_kit::test]
fn a_header_orders_up_down_and_not_at_all(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    for (order, mark) in [
        ("id", Some("Ascending")),
        ("id desc", Some("Descending")),
        ("", None),
    ] {
        click("column-0", cx);
        assert_eq!(applied(&mut commands, cx), ("".into(), order.into()));
        assert_eq!(typed(&panel, cx), ("".into(), order.into()));
        assert_eq!(label("order-0", cx).as_deref(), mark);
    }
}

#[gpui_kit::test]
fn shift_adds_a_column_and_the_headers_number_them(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    click("column-1", cx);
    assert_eq!(applied(&mut commands, cx).1, "\"Full Name\"");
    click_with("column-0", Modifiers::shift(), cx);
    assert_eq!(applied(&mut commands, cx).1, "\"Full Name\", id");
    click_with("column-0", Modifiers::shift(), cx);
    assert_eq!(applied(&mut commands, cx).1, "\"Full Name\", id desc");

    assert_eq!(label("order-1", cx).as_deref(), Some("Ascending 1"));
    assert_eq!(label("order-0", cx).as_deref(), Some("Descending 2"));

    click_with("column-0", Modifiers::default(), cx);
    assert_eq!(applied(&mut commands, cx).1, "id");
}

#[gpui_kit::test]
fn the_headers_follow_the_order_typed(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    type_into("grid-order", "lower(body), ID desc", cx);
    assert_eq!(label("order-0", cx).as_deref(), Some("Descending 2"));

    type_into("grid-where", "id > 6", cx);
    click_with("column-2", Modifiers::shift(), cx);
    let expected = ("id > 6".into(), "lower(body), ID desc, sold".into());
    assert_eq!(applied(&mut commands, cx), expected);
}

#[gpui_kit::test]
fn a_dragged_header_orders_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("column-1").bounds().center()
    });
    let none = Modifiers::default();
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    for by in [6., 12., 2.] {
        cx.simulate_mouse_move(at + point(px(by), px(0.)), MouseButton::Left, none);
    }
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    cx.run_until_parked();
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn the_header_s_menu_orders_adds_and_clears(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    right_click("column-0", cx);
    // "Clear order" is disabled, so the arrows pass over it.
    submenu(1, cx);
    click("order-descending", cx);
    assert_eq!(applied(&mut commands, cx).1, "id desc");

    right_click("column-1", cx);
    submenu(1, cx);
    click("add-ascending", cx);
    assert_eq!(applied(&mut commands, cx).1, "id desc, \"Full Name\"");

    right_click("column-0", cx);
    submenu(1, cx);
    click("add-none", cx);
    assert_eq!(applied(&mut commands, cx).1, "\"Full Name\"");

    right_click("column-0", cx);
    click("clear-order", cx);
    assert_eq!(applied(&mut commands, cx).1, "");
}

#[gpui_kit::test]
fn a_cell_adds_to_the_filter_typed(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    type_into("grid-where", "id = 1 or id = 7", cx);
    filter_by("cell-0-1", "filter-equal", cx);
    let filter = "(id = 1 or id = 7) and \"Full Name\" = 'O''Brien'";
    assert_eq!(applied(&mut commands, cx).0, filter);

    filter_by("cell-0-2", "filter-greater", cx);
    let filter = format!("{filter} and sold > '2025-01-02'");
    assert_eq!(applied(&mut commands, cx).0, filter);

    filter_by("cell-0-0", "filter-not-equal", cx);
    let filter = format!("{filter} and id <> 7");
    assert_eq!(applied(&mut commands, cx).0, filter);
    assert_eq!(typed(&panel, cx).0, filter);
}

#[gpui_kit::test]
fn a_cell_offers_what_its_type_and_value_allow(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let all = [
        "filter-equal",
        "filter-not-equal",
        "filter-greater",
        "filter-less",
        "filter-null",
        "filter-not-null",
    ];
    for (cell, offered) in [
        ("cell-0-0", &all[..]),
        ("cell-0-1", &[all[0], all[1], all[4], all[5]]),
        ("cell-0-3", &all[4..]),
        ("cell-1-0", &all[..]),
        ("cell-1-1", &all[4..]),
    ] {
        right_click(cell, cx);
        submenu(0, cx);
        let found: Vec<_> = all.into_iter().filter(|id| shown(id, cx)).collect();
        assert_eq!(found, offered, "{cell}");
        press("escape", cx);
        press("escape", cx);
    }
    filter_by("cell-1-1", "filter-null", cx);
    assert_eq!(applied(&mut commands, cx).0, "\"Full Name\" is null");
}

#[gpui_kit::test]
fn the_keyboard_opens_the_cell_s_menu_and_gets_the_cells_back(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 0, cx);
    press("shift-f10", cx);
    submenu(0, cx);
    press("enter", cx);
    assert_eq!(applied(&mut commands, cx).0, "id = 7");

    press("shift-f10", cx);
    press("escape", cx);
    press("down shift-f10", cx);
    submenu(0, cx);
    press("enter", cx);
    assert_eq!(applied(&mut commands, cx).0, "id = 7 and id = 8");
}

#[gpui_kit::test]
fn pending_changes_stay_and_nothing_asks(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 1, cx);
    change("amy", 1, &mut commands, cx);

    click("column-0", cx);
    cx.run_until_parked();
    let BrowseCommand::ApplyFilter(_, order, reply) = sent(&mut commands) else {
        panic!("expected the order to be applied");
    };
    assert_eq!(order, "id");
    let mut kept = page();
    kept.pending = 1;
    kept.edits = vec![(0, 1, Some("amy".to_owned()).into())];
    reply.send(Ok(kept)).expect("the grid waits");

    assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
    assert!(shown("pending-0-1", cx));
    // The filter is by what the cell shows.
    filter_by("cell-0-1", "filter-equal", cx);
    assert_eq!(applied(&mut commands, cx).0, "\"Full Name\" = 'amy'");
}

#[gpui_kit::test]
fn a_change_that_cannot_be_made_leaves_the_fields(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    type_into("grid-where", "id = 'x", cx);
    filter_by("cell-0-0", "filter-equal", cx);
    assert!(commands.next().is_none());
    assert_eq!(typed(&panel, cx).0, "id = 'x");
    let status = label("grid-status", cx);
    assert_eq!(status.as_deref(), Some("WHERE is not complete"));

    // One the server refuses stays in the field too, to be mended.
    click("column-3", cx);
    let BrowseCommand::ApplyFilter(_, order, reply) = sent(&mut commands) else {
        panic!("expected the order to be applied");
    };
    let error = CoreError::UnexpectedResult("no ordering operator".into());
    reply.send(Err(error)).expect("the grid waits");
    assert_eq!(typed(&panel, cx), ("id = 'x".into(), order));

    // While it waits for an answer the grid takes no other.
    click("grid-where", cx);
    enter(cx);
    click("column-0", cx);
    assert_eq!(typed(&panel, cx).1, "body");
}

/// Neither the header nor the cell offers to change the fields.
fn assert_offers_nothing(commands: &mut Commands, cx: &mut VisualTestContext) {
    click("column-0", cx);
    click_with("column-0", Modifiers::shift(), cx);
    assert!(commands.next().is_none());
    right_click("column-0", cx);
    assert!(shown("copy-column", cx) && !shown("clear-order", cx));
    press("escape", cx);
    right_click("cell-0-0", cx);
    press("up right", cx);
    assert!(shown("copy-tsv", cx) && !shown("filter-null", cx));
    press("escape", cx);
}

#[gpui_kit::test]
fn a_collection_is_not_ordered(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open_on(Engine::MongoDb, page(), cx);
    assert_offers_nothing(&mut commands, cx);
}

#[gpui_kit::test]
fn a_console_s_result_is_not_ordered(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let (columns, rows) = (page().window.columns, page().window.rows);
    let result = RowSet {
        columns,
        rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    assert_offers_nothing(&mut commands, cx);
}

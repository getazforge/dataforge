//! Selecting several cells with the mouse and the arrows, copying them and adding them up.

use std::time::{Duration, Instant};

use df_driver_api::{Column, RowSet};
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};

use super::copy_tests::{self, build, copy, select};
use super::{GridPanel, SelectionSummary};
use crate::backend::Backend;

fn result<'a>(
    names: &[&str],
    rows: Vec<Vec<Option<String>>>,
    cx: &'a mut TestAppContext,
) -> (Entity<GridPanel>, &'a mut VisualTestContext) {
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    let columns = names.iter().map(|name| Column {
        name: (*name).into(),
        type_name: if *name == "name" { "text" } else { "numeric" }.into(),
    });
    let set = RowSet {
        columns: columns.collect(),
        rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&set, cx));
    cx.run_until_parked();
    (panel, cx)
}

/// Four rows of a number with a NULL, another number and a text.
fn numbers(cx: &mut TestAppContext) -> (Entity<GridPanel>, &mut VisualTestContext) {
    let row = |a: Option<&str>, b: &str, name: &str| {
        vec![
            a.map(str::to_owned),
            Some(b.to_owned()),
            Some(name.to_owned()),
        ]
    };
    let rows = vec![
        row(Some("1"), "0.5", "ann"),
        row(None, "2", "bob"),
        row(Some("3"), "4", "eve"),
        row(Some("7"), "8", "joe"),
    ];
    result(&["a", "b", "name"], rows, cx)
}

fn middle(id: &'static str, cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    })
}

fn click(id: &'static str, modifiers: Modifiers, cx: &mut VisualTestContext) {
    let at = middle(id, cx);
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

fn drag(from: Point<Pixels>, to: &[Point<Pixels>], cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for &position in to {
        cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
    }
    let end = to.last().copied().unwrap_or(from);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

/// The cells selected, those that hold a value and their sum.
type Totals = Option<(usize, usize, Option<String>)>;

fn totals(summary: Option<SelectionSummary>) -> Totals {
    summary.map(|summary| (summary.cells, summary.count, summary.sum))
}

fn whole(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Option<SelectionSummary> {
    cx.run_until_parked();
    panel.read_with(cx, |panel, _| panel.selection_summary().cloned())
}

fn summary(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Totals {
    totals(whole(panel, cx))
}

fn of(cells: usize, count: usize, sum: Option<&str>) -> Totals {
    Some((cells, count, sum.map(str::to_owned)))
}

/// Average, minimum, maximum and median of what is selected.
fn statistics(
    panel: &Entity<GridPanel>,
    selection: TableSelection,
    cx: &mut VisualTestContext,
) -> [Option<String>; 4] {
    select(panel, selection, cx);
    let summary = whole(panel, cx).expect("several cells are selected");
    [summary.average, summary.min, summary.max, summary.median]
}

#[gpui_kit::test]
fn shift_and_a_click_select_up_to_there_from_the_first_cell(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);

    click("cell-1-1", Modifiers::default(), cx);
    assert_eq!(summary(&panel, cx), None);
    click("cell-2-0", Modifiers::shift(), cx);
    assert_eq!(summary(&panel, cx), of(4, 3, Some("9")));
    // It still starts at the first cell, now on the other side.
    click("cell-0-1", Modifiers::shift(), cx);
    assert_eq!(summary(&panel, cx), of(2, 2, Some("2.5")));

    click("cell-0-1", Modifiers::default(), cx);
    assert_eq!(summary(&panel, cx), None);
    assert_eq!(copy(cx), "0.5");
}

#[gpui_kit::test]
fn a_drag_selects_the_cells_it_crosses(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    let [start, over, end] = ["cell-0-0", "cell-1-1", "cell-2-1"].map(|id| middle(id, cx));

    drag(start, &[over, end], cx);
    assert_eq!(summary(&panel, cx), of(6, 5, Some("10.5")));

    // The button is up: the pointer selects nothing more.
    let last = middle("cell-3-2", cx);
    cx.simulate_mouse_move(last, None, Modifiers::default());
    assert_eq!(summary(&panel, cx), of(6, 5, Some("10.5")));
}

#[gpui_kit::test]
fn a_drag_along_a_row_does_not_select_the_row(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    let [start, end] = ["cell-2-1", "cell-2-0"].map(|id| middle(id, cx));

    drag(start, &[end], cx);
    assert_eq!(summary(&panel, cx), of(2, 2, Some("7")));

    // Nor when it ends in the row's margin.
    let left = cx.update(|window, _| window.find("cell-2-0").bounds().left());
    drag(start, &[end, point(left - px(14.), end.y)], cx);
    assert_eq!(summary(&panel, cx), of(2, 2, Some("7")));
}

#[gpui_kit::test]
fn shift_and_the_arrows_move_the_end_and_an_arrow_or_escape_lets_go(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);

    cx.simulate_keystrokes("shift-down shift-down shift-right");
    assert_eq!(summary(&panel, cx), of(6, 5, Some("10.5")));
    cx.simulate_keystrokes("shift-up shift-left");
    assert_eq!(summary(&panel, cx), of(2, 1, Some("1")));
    // There is nothing beyond the edge.
    cx.simulate_keystrokes("shift-left");
    assert_eq!(summary(&panel, cx), of(2, 1, Some("1")));

    cx.simulate_keystrokes("down");
    assert_eq!(summary(&panel, cx), None);
    assert_eq!(copy(cx), "3");

    cx.simulate_keystrokes("shift-down");
    assert_eq!(summary(&panel, cx), of(2, 2, Some("10")));
    cx.simulate_keystrokes("escape");
    assert_eq!(summary(&panel, cx), None);
}

#[gpui_kit::test]
fn a_range_copies_as_tsv_with_its_header(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    select(&panel, TableSelection::Cell(0, 1), cx);

    cx.simulate_keystrokes("shift-down shift-right");
    assert_eq!(copy(cx), "b\tname\n0.5\tann\n2\tbob\n");
}

#[gpui_kit::test]
fn a_row_and_a_column_are_added_up_too(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);

    select(&panel, TableSelection::Row(1), cx);
    assert_eq!(summary(&panel, cx), of(3, 2, None));
    select(&panel, TableSelection::Column(0), cx);
    assert_eq!(summary(&panel, cx), of(4, 3, Some("11")));
    select(&panel, TableSelection::Column(2), cx);
    assert_eq!(summary(&panel, cx), of(4, 4, None));
}

#[gpui_kit::test]
fn numbers_give_an_average_and_a_median_and_text_its_first_and_last(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    let some = |values: [&str; 4]| values.map(|value| Some(value.to_owned()));

    // A NULL is left out of the three that remain.
    let a = statistics(&panel, TableSelection::Column(0), cx);
    assert_eq!(a, some(["3.6667", "1", "7", "3"]));
    let b = statistics(&panel, TableSelection::Column(1), cx);
    assert_eq!(b, some(["3.625", "0.5", "8.0", "3.0"]));

    let names = statistics(&panel, TableSelection::Column(2), cx);
    let [min, max] = ["ann", "joe"].map(|name| Some(name.to_owned()));
    assert_eq!(names, [None, min, max, None]);

    // A row of numbers and a text: the numbers only.
    let row = statistics(&panel, TableSelection::Row(3), cx);
    assert_eq!(row, some(["7.5", "7", "8", "7.5"]));
}

#[gpui_kit::test]
fn dates_have_a_first_and_a_last_one_and_intervals_do_not(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    let types = [("at", "date"), ("for", "interval"), ("took", "TIME")];
    let columns = types.map(|(name, type_name)| Column {
        name: name.into(),
        type_name: type_name.into(),
    });
    let row = |values: [&str; 3]| values.map(|value| Some(value.to_owned())).to_vec();
    let set = RowSet {
        columns: columns.into(),
        rows: vec![
            row(["2025-03-01", "10 days", "99:00:00"]),
            row(["2024-12-31", "2 days", "100:00:00"]),
        ],
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&set, cx));

    let [first, last] = ["2024-12-31", "2025-03-01"].map(|date| Some(date.to_owned()));
    let dates = statistics(&panel, TableSelection::Column(0), cx);
    assert_eq!(dates, [None, first, last, None]);
    // Nor does a MySQL TIME past a day compare as written.
    for column in [1, 2] {
        let spans = statistics(&panel, TableSelection::Column(column), cx);
        assert_eq!(spans, [None, None, None, None]);
    }
}

#[gpui_kit::test]
fn other_rows_forget_the_range(cx: &mut TestAppContext) {
    let (panel, cx) = numbers(cx);
    select(&panel, TableSelection::Cell(0, 0), cx);
    cx.simulate_keystrokes("shift-right");
    assert!(summary(&panel, cx).is_some());

    panel.update(cx, |panel, cx| panel.show_result(&copy_tests::rows(), cx));

    assert_eq!(summary(&panel, cx), None);
}

#[gpui_kit::test]
fn ten_thousand_rows_are_added_up_at_once(cx: &mut TestAppContext) {
    let names = ["a", "b", "c", "d", "e"];
    let rows = (0..10_000)
        .map(|row| vec![Some(format!("{row}.25")); names.len()])
        .collect();
    let (panel, cx) = result(&names, rows, cx);
    select(&panel, TableSelection::Cell(0, 0), cx);
    let area = panel.read_with(cx, |panel, cx| {
        let delegate = panel.table.read(cx).delegate();
        delegate.area(TableSelection::Column(0), cx)
    });
    let mut area = area.expect("the column has rows");
    area.columns = 0..names.len();

    // The best of a few: the machine may be busy with something else.
    let (took, total) = panel.read_with(cx, |panel, cx| {
        let delegate = panel.table.read(cx).delegate();
        let runs = (0..5).map(|_| {
            let started = Instant::now();
            let total = delegate.summarize(&area);
            (started.elapsed(), total)
        });
        runs.min_by_key(|(took, _)| *took).expect("it ran")
    });

    assert_eq!(totals(total), of(50_000, 50_000, Some("249987500.00")));
    // A debug build on a busy machine can be over the limit with nothing wrong.
    let in_time = cfg!(debug_assertions) || took < Duration::from_millis(50);
    assert!(in_time, "it took {took:?}");
}

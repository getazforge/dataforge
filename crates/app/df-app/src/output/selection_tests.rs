//! What the panel says of the cells selected in the grid on screen.

use std::cell::Cell;
use std::rc::Rc;

use df_driver_api::{Column, ExecOutcome, RowSet};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::View;
use super::tests::{answer, on_screen, open, run_request, statement};
use crate::grid::SelectionSummary;
use crate::workspace::tests::click;

fn shift_click(id: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(id, Modifiers::shift(), cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_panel_tells_when_the_cells_selected_in_its_result_change(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let panel = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    click("run", cx);
    let (_, sql, reply) = run_request(&mut commands);
    let column = |name: &str| Column {
        name: name.into(),
        type_name: "int4".into(),
    };
    let set = RowSet {
        columns: vec![column("a"), column("b")],
        rows: vec![
            vec![Some("1".into()), Some("2".into())],
            vec![Some("3".into()), None],
        ],
        has_more: false,
    };
    answer(reply, vec![statement(&sql, Ok(ExecOutcome::Rows(set)))], 0);
    cx.run_until_parked();
    let summary =
        |cx: &mut VisualTestContext| panel.read_with(cx, |panel, cx| panel.selection_summary(cx));
    click("cell-0-0", cx);
    assert_eq!(summary(cx), None);
    let told = Rc::new(Cell::new(false));
    let hears = told.clone();
    cx.update(|_, cx| cx.observe(&panel, move |_, _| hears.set(true)).detach());

    shift_click("cell-1-1", cx);

    assert!(told.get());
    let selected = SelectionSummary {
        cells: 4,
        count: 3,
        sum: Some("6".into()),
        average: Some("2".into()),
        median: Some("2".into()),
        min: Some("1".into()),
        max: Some("3".into()),
    };
    assert_eq!(summary(cx), Some(selected));

    // The grid is no longer on screen.
    let output = on_screen(&workspace, cx);
    output.update(cx, |output, cx| output.select(View::Messages, cx));
    assert_eq!(summary(cx), None);
}

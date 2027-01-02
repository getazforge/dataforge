//! Pasting cells into an open table against the fake backend.

use df_core::grid::{Staged, Window as RowWindow};
use df_driver_api::{Column, Engine, Row, RowSet};
use gpui_kit::component::table::TableSelection;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};

use super::GridPanel;
use super::copy_tests::{clipboard, copy, select};
use super::edit_tests::open_on;
use super::tests::{Commands, sent};
use crate::backend::{BrowseCommand, Page, PasteAt, PasteRow, Pasted};
use crate::notifications;

const HARD: &str = "a\tb\n\"c\"";

fn columns() -> Vec<Column> {
    let column = |name: &str| Column {
        name: name.into(),
        type_name: "text".into(),
    };
    vec![column("id"), column("a"), column("b")]
}

/// Three rows of `(id, a, b)`: the first holds what a copy has to quote, and a NULL.
fn rows() -> Vec<Row> {
    let row = |cells: [Option<&str>; 3]| cells.map(|cell| cell.map(str::to_owned)).to_vec();
    vec![
        row([Some("1"), Some(HARD), None]),
        row([Some("2"), Some(""), Some("x")]),
        row([Some("3"), Some("y"), Some("z")]),
    ]
}

fn page(has_more: bool) -> Page {
    let mut page = Page::from(RowWindow {
        columns: columns(),
        rows: rows(),
        first_row: 0,
        has_more,
    });
    page.key = vec!["id".into()];
    page
}

fn open(
    has_more: bool,
    cx: &mut TestAppContext,
) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    open_on(Engine::Postgres, page(has_more), cx)
}

/// Selects the cell at `from`, then extends the selection with `keys`.
fn range(panel: &Entity<GridPanel>, from: (usize, usize), keys: &str, cx: &mut VisualTestContext) {
    select(panel, TableSelection::Cell(from.0, from.1), cx);
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn press_paste(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("secondary-v");
    cx.run_until_parked();
}

fn paste(text: &str, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    press_paste(cx);
}

/// Each pasted cell: the row of the grid, the column and the value.
type Cells = Vec<(usize, String, Option<String>)>;

fn cells(rows: &[PasteRow]) -> Cells {
    rows.iter()
        .flat_map(|row| {
            let cell = |(column, value): &(String, Staged)| {
                (row.number, column.clone(), value.value().clone())
            };
            row.cells.iter().map(cell)
        })
        .collect()
}

fn cell(row: usize, column: &str, value: Option<&str>) -> (usize, String, Option<String>) {
    (row, column.to_owned(), value.map(str::to_owned))
}

fn pasted(commands: &mut Commands) -> Cells {
    let BrowseCommand::Paste(rows, _) = sent(commands) else {
        panic!("expected a paste");
    };
    cells(&rows)
}

fn nothing_sent(commands: &mut Commands) -> bool {
    commands.next().is_none()
}

/// The details of the notices so far.
fn notices(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        notices
            .filter_map(|notice| Some(notice.detail.as_ref()?.to_string()))
            .collect()
    })
}

fn pending(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> usize {
    panel.read_with(cx, |panel, cx| panel.table.read(cx).delegate().pending)
}

#[gpui_kit::test]
fn a_copied_range_pastes_back_with_its_tabs_breaks_quotes_and_null(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    range(&panel, (0, 1), "shift-right", cx);
    let text = copy(cx);
    assert!(text.starts_with("a\tb\n"), "with its header: {text:?}");

    select(&panel, TableSelection::Cell(2, 1), cx);
    paste(&text, cx);

    assert_eq!(
        pasted(&mut commands),
        [cell(3, "a", Some(HARD)), cell(3, "b", None)]
    );
}

#[gpui_kit::test]
fn quotes_inside_a_pasted_field_stay(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    select(&panel, TableSelection::Cell(0, 1), cx);
    paste("say \"hi\"\t5\" pipe", cx);

    assert_eq!(
        pasted(&mut commands),
        [
            cell(1, "a", Some("say \"hi\"")),
            cell(1, "b", Some("5\" pipe"))
        ]
    );
}

#[gpui_kit::test]
fn a_cell_copied_alone_pastes_as_it_was(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    for (from, value) in [((0, 1), Some(HARD)), ((0, 2), None), ((1, 1), Some(""))] {
        select(&panel, TableSelection::Cell(from.0, from.1), cx);
        cx.simulate_keystrokes("secondary-c");
        cx.run_until_parked();

        select(&panel, TableSelection::Cell(2, 2), cx);
        cx.update(|_, cx| {
            // `select` put its own text on the clipboard.
            let text = cx.global::<super::copy::Copied>().text.clone();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        });
        press_paste(cx);

        let BrowseCommand::Paste(rows, reply) = sent(&mut commands) else {
            panic!("expected a paste of {value:?}");
        };
        assert_eq!(cells(&rows), [cell(3, "b", value)]);
        drop(reply);
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn text_from_elsewhere_is_read_as_tsv(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    select(&panel, TableSelection::Cell(1, 1), cx);

    paste("\"q \"\"1\"\"\"\tNULL\r\n\t\"NULL\"\r\n", cx);

    assert_eq!(
        pasted(&mut commands),
        [
            cell(2, "a", Some("q \"1\"")),
            cell(2, "b", None),
            cell(3, "a", Some("")),
            cell(3, "b", Some("NULL")),
        ]
    );
}

#[gpui_kit::test]
fn one_value_fills_the_selected_cells(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    range(&panel, (1, 1), "shift-down shift-right", cx);

    paste("y\n", cx);

    // The third row's `a` holds `y` already.
    assert_eq!(
        pasted(&mut commands),
        [
            cell(2, "a", Some("y")),
            cell(2, "b", Some("y")),
            cell(3, "b", Some("y")),
        ]
    );
}

#[gpui_kit::test]
fn a_staged_paste_is_shown_as_pending(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    select(&panel, TableSelection::Cell(0, 1), cx);
    paste("new\tnewer", cx);
    let BrowseCommand::Paste(rows, reply) = sent(&mut commands) else {
        panic!("expected a paste");
    };
    assert!(matches!(rows[0].at, PasteAt::Held(ref at) if at.row == 0));

    let mut staged = page(false);
    staged.pending = 1;
    reply
        .send(Ok(Pasted::Staged(Box::new(staged))))
        .expect("the grid waits");
    cx.run_until_parked();

    select(&panel, TableSelection::Cell(0, 2), cx);
    assert_eq!(copy(cx), "newer");
    assert_eq!(pending(&panel, cx), 1);
}

#[gpui_kit::test]
fn a_block_that_does_not_fit_pastes_nothing(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    for (at, text) in [((2, 1), "1\n2"), ((0, 2), "1\t2")] {
        select(&panel, TableSelection::Cell(at.0, at.1), cx);
        paste(text, cx);
        assert!(nothing_sent(&mut commands), "{text:?}");
    }
    assert_eq!(notices(cx), ["The block does not fit in the grid"; 2]);
    assert_eq!(clipboard(cx), "1\t2");
}

#[gpui_kit::test]
fn one_value_does_not_fill_a_column_that_is_not_all_loaded(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(true, cx);
    select(&panel, TableSelection::Column(1), cx);

    paste("v", cx);

    assert!(nothing_sent(&mut commands));
    assert_eq!(notices(cx), ["Not every row of the column is loaded"]);
}

#[gpui_kit::test]
fn a_refused_value_is_named_and_nothing_stays_pending(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    select(&panel, TableSelection::Cell(1, 1), cx);
    paste("v", cx);
    let BrowseCommand::Paste(_, reply) = sent(&mut commands) else {
        panic!("expected a paste");
    };

    let refused = Pasted::Refused {
        row: 2,
        column: "a".into(),
        message: "not a label".into(),
    };
    reply.send(Ok(refused)).expect("the grid waits");
    cx.run_until_parked();

    assert_eq!(notices(cx), ["Row 2, column a: not a label"]);
    assert_eq!(pending(&panel, cx), 0);
    select(&panel, TableSelection::Cell(1, 1), cx);
    assert_eq!(copy(cx), "");
}

#[gpui_kit::test]
fn a_query_result_takes_no_paste(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(false, cx);
    panel.update(cx, |panel, cx| {
        let result = RowSet {
            columns: columns(),
            rows: rows(),
            has_more: false,
        };
        panel.show_result(&result, cx);
    });
    select(&panel, TableSelection::Cell(0, 0), cx);

    paste("v", cx);

    assert!(nothing_sent(&mut commands));
    assert!(notices(cx).is_empty());
}

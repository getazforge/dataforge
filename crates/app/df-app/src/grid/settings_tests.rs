//! The grid follows the settings: how it draws, its page size and its formats.

use df_core::settings::{DateFormat, NumberFormat};
use df_core::{CsvFormat, Format, Settings};
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, Entity, Pixels, TestAppContext, VisualTestContext, px};
use tokio::sync::mpsc::UnboundedReceiver;

use super::GridPanel;
use super::copy_tests::{build, copy, pick, select};
use super::editor::Field;
use super::layout_tests::width;
use super::tests::table_named;
use crate::backend::{Backend, BrowseCommand, Command, Page};
use crate::data_transfer::Destination;
use crate::transfer::formats;
use crate::{preferences, theme};

fn change(change: impl FnOnce(&mut Settings), cx: &mut App) {
    let mut settings = preferences::get(cx).clone();
    change(&mut settings);
    preferences::set(settings, cx);
}

/// A row of a number, a date and a NULL.
fn rows() -> RowSet {
    let column = |name: &str, type_name: &str| Column {
        name: name.into(),
        type_name: type_name.into(),
    };
    RowSet {
        columns: vec![
            column("total", "numeric(12,2)"),
            column("day", "date"),
            column("note", "text"),
        ],
        rows: vec![vec![
            Some("1234567.50".into()),
            Some("2026-12-31".into()),
            None,
        ]],
        has_more: false,
    }
}

type Opened<'a> = (
    Entity<GridPanel>,
    UnboundedReceiver<Command>,
    &'a mut VisualTestContext,
);

fn grid(cx: &mut TestAppContext) -> Opened<'_> {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(None, cx));
    let (backend, mut received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    open_table(&panel, &mut received, cx);
    (panel, received, cx)
}

fn open_table(
    panel: &Entity<GridPanel>,
    received: &mut UnboundedReceiver<Command>,
    cx: &mut VisualTestContext,
) {
    panel.update(cx, |panel, cx| panel.open_table(table_named("t"), cx));
    let Ok(Command::Browse(BrowseCommand::OpenTable(_, _, reply))) = received.try_recv() else {
        panic!("expected the table to be opened");
    };
    let set = rows();
    let page: Page = df_core::grid::Window {
        columns: set.columns,
        rows: set.rows,
        first_row: 0,
        has_more: false,
    }
    .into();
    reply.send(Ok(page)).expect("the grid waits");
    cx.run_until_parked();
    let related = received.try_recv();
    assert!(matches!(
        related,
        Ok(Command::Browse(BrowseCommand::Referencing(..)))
    ));
}

/// What the cells of the first row draw.
fn drawn(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> Vec<String> {
    panel.read_with(cx, |panel, cx| {
        let delegate = panel.table.read(cx).delegate();
        (0..3)
            .map(|column| delegate.line(column, &delegate.cell(0, column)).to_string())
            .collect()
    })
}

fn cell_height(cx: &mut VisualTestContext) -> Pixels {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("cell-0-0").bounds().size.height
    })
}

fn page_size(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> usize {
    panel.read_with(cx, |panel, cx| panel.table.read(cx).delegate().page_size)
}

#[gpui_kit::test]
fn an_open_grid_changes_its_null_text_and_its_font_at_once(cx: &mut TestAppContext) {
    let (panel, _received, cx) = grid(cx);
    assert_eq!(drawn(&panel, cx)[2], "NULL");
    let (narrow, low) = (width(&panel, 0, cx), cell_height(cx));

    cx.update(|_, cx| {
        change(
            |settings| {
                settings.null_text = "(none)".into();
                settings.grid_font_size = 26;
            },
            cx,
        );
    });

    assert_eq!(drawn(&panel, cx)[2], "(none)");
    assert!(width(&panel, 0, cx) > narrow);
    assert!(cell_height(cx) >= low + px(20.));
}

#[gpui_kit::test]
fn dates_and_numbers_are_drawn_and_not_copied_or_edited_as_the_settings_say(
    cx: &mut TestAppContext,
) {
    let (panel, _received, cx) = grid(cx);
    cx.update(|_, cx| {
        change(
            |settings| {
                settings.date_format = DateFormat::DayFirst;
                settings.number_format = NumberFormat::Comma;
            },
            cx,
        );
    });
    assert_eq!(drawn(&panel, cx), ["1,234,567.50", "31/12/2026", "NULL"]);

    select(&panel, TableSelection::Row(0), cx);
    assert_eq!(copy(cx), "total\tday\tnote\n1234567.50\t2026-12-31\t\n");
    select(&panel, TableSelection::Cell(0, 1), cx);
    assert_eq!(copy(cx), "2026-12-31");

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let editing = panel.read_with(cx, |panel, cx| {
        let editor = panel.table.read(cx).delegate().editor.as_ref();
        match editor.expect("the editor is open").field() {
            Field::Text(input) => input.read(cx).value().to_string(),
            Field::Labels(..) => panic!("a date has no labels"),
            Field::Nested(_) => panic!("a date has no nested value"),
        }
    });
    assert_eq!(editing, "2026-12-31");
}

#[gpui_kit::test]
fn a_custom_null_text_is_not_copied(cx: &mut TestAppContext) {
    let (panel, _received, cx) = grid(cx);
    cx.update(|_, cx| change(|settings| settings.null_text = "(none)".into(), cx));

    select(&panel, TableSelection::Cell(0, 2), cx);
    assert_eq!(copy(cx), "");
}

#[gpui_kit::test]
fn the_next_table_has_pages_of_the_size_set(cx: &mut TestAppContext) {
    let (panel, mut received, cx) = grid(cx);
    assert_eq!(page_size(&panel, cx), 200);

    cx.update(|_, cx| change(|settings| settings.page_size = 50, cx));
    assert_eq!(page_size(&panel, cx), 200);
    open_table(&panel, &mut received, cx);
    assert_eq!(page_size(&panel, cx), 50);
    let backend = panel.read_with(cx, |panel, cx| {
        panel.table.read(cx).delegate().backend.clone()
    });
    assert_eq!(backend.page_size(), 50);
}

#[gpui_kit::test]
fn a_described_format_is_offered_to_copy_and_to_export(cx: &mut TestAppContext) {
    let (panel, _received, cx) = grid(cx);
    let mine = CsvFormat {
        name: "Mine".into(),
        separator: '|',
        quote: '\'',
        header: false,
        null_text: "nil".into(),
    };
    cx.update(|_, cx| change(|settings| settings.csv_formats = vec![mine.clone()], cx));

    select(&panel, TableSelection::Cell(0, 0), cx);
    assert_eq!(pick("cell-0-0", 2, cx), "1234567.50|2026-12-31|nil\n");

    let offered = cx.update(|_, cx| formats(Engine::Postgres, cx));
    let names: Vec<_> = offered.iter().map(|(name, _)| name.as_ref()).collect();
    assert_eq!(
        names,
        [
            "CSV",
            "TSV",
            "Mine",
            "JSON",
            "XLSX",
            "Markdown",
            "SQL INSERT"
        ]
    );
    assert_eq!(offered[2].1, Format::Delimited(mine));

    let path = std::env::temp_dir().join(format!("df-app-described-{}.csv", std::process::id()));
    panel.update(cx, |panel, cx| {
        panel.show_result(&rows(), cx);
        let source = panel.table.read(cx).delegate().exported();
        let to = Destination::File(path.clone());
        panel.export_to(source.expect("a result"), offered[2].1.clone(), to, cx);
    });
    cx.run_until_parked();
    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::remove_file(path).expect("the file is removed");
    assert_eq!(text, "1234567.50|2026-12-31|nil\n");
}

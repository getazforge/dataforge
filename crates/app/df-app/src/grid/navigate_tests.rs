//! Paging, the page size, reading again and exporting, against the fake backend.

use df_core::{CoreError, Format};
use gpui_kit::component::table::TableSelection;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::oneshot::Sender;

use super::GridPanel;
use super::tests::{Commands, click, count, label, open, page, rows, sent, shown};
use super::{row_tests, tests};
use crate::backend::{BrowseCommand, Page};

type PageReply = Sender<Result<Page, CoreError>>;

/// The page read the grid waits for, by the row it asks for.
fn read(commands: &mut Commands) -> (u64, PageReply) {
    assert!(commands.next().is_none());
    let Some(BrowseCommand::GotoRow(row, reply)) = commands.pages.pop() else {
        panic!("expected a page read");
    };
    (row, reply)
}

/// `open`, whose table shows 1, 2 and 3 in pages of two rows, all of them read.
fn open_in_twos(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    let (panel, mut commands, cx) = open(cx);
    let (_, reply) = read(&mut commands);
    let mut rest = page(&["3"], false);
    rest.window.first_row = 2;
    reply.send(Ok(rest)).expect("the grid waits");
    panel.update(cx, |panel, cx| {
        panel.table.update(cx, |state, cx| {
            state.delegate_mut().page_size = 2;
            cx.notify();
        });
    });
    (panel, commands, cx)
}

fn enabled(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).disabled() != Some(true)
    })
}

#[gpui_kit::test]
fn the_range_and_the_buttons_follow_the_page_on_screen(cx: &mut TestAppContext) {
    let (_panel, _commands, cx) = open_in_twos(cx);

    assert_eq!(label("grid-rows", cx).as_deref(), Some("3–3 of 3"));
    assert!(enabled("page-first", cx) && enabled("page-previous", cx));
    assert!(!enabled("page-next", cx) && !enabled("page-last", cx));
}

#[gpui_kit::test]
fn the_last_page_is_counted_before_it_is_read(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let (_, next_page) = read(&mut commands);

    click("page-last", cx);
    count(&mut commands, 1234);
    cx.run_until_parked();
    // One read at a time: the one on its way comes first.
    let mut rest = page(&["4"], true);
    rest.window.first_row = 3;
    next_page.send(Ok(rest)).expect("the grid waits");
    cx.run_until_parked();

    let (row, _reply) = read(&mut commands);
    assert_eq!(row, 1234);
}

#[gpui_kit::test]
fn refresh_reads_the_rows_on_screen_again(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    commands.pages.clear();
    assert!(commands.next().is_none());
    commands.pages.clear();

    click("reload-rows", cx);
    let (row, reply) = read(&mut commands);
    assert_eq!(row, 1);
    assert_eq!(rows(&panel, cx), ["1", "2", "3"]);
    reply.send(Ok(page(&["1", "4"], false))).expect("waits");

    assert_eq!(rows(&panel, cx), ["1", "4"]);
    assert_eq!(label("grid-rows", cx).as_deref(), Some("1–2 of 2"));
}

#[gpui_kit::test]
fn another_page_size_reads_the_same_rows_again(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);

    panel.update(cx, |panel, cx| {
        panel
            .table
            .update(cx, |state, cx| state.delegate_mut().resize_pages(500, cx));
    });
    let BrowseCommand::ResizePages(size, table, reply) = tests::sent(&mut commands) else {
        panic!("expected another page size");
    };
    assert_eq!((size, table.table.as_str()), (500, "t"));
    reply.send(Ok(page(&["1", "2"], false))).expect("waits");

    assert_eq!(rows(&panel, cx), ["1", "2"]);
}

#[gpui_kit::test]
fn the_page_size_waits_for_pending_changes(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = row_tests::open(cx);
    assert!(enabled("page-size", cx));

    row_tests::add_row(&mut commands, cx);

    assert!(!enabled("page-size", cx));
}

#[gpui_kit::test]
fn a_row_is_deleted_from_the_toolbar_once_selected(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = row_tests::open(cx);
    assert!(!enabled("delete-row", cx));

    row_tests::select(&panel, TableSelection::Row(1), cx);

    assert!(enabled("delete-row", cx));
}

#[gpui_kit::test]
fn an_export_writes_every_row_and_can_be_stopped(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let path = std::path::PathBuf::from("rows.csv");

    panel.update(cx, |panel, cx| {
        panel.export_to(path.clone(), Format::Csv, cx)
    });
    let BrowseCommand::Export(export, reply) = sent(&mut commands) else {
        panic!("expected an export");
    };
    assert_eq!((export.rows.table.as_str(), &export.path), ("t", &path));
    click("stop-export", cx);
    assert!(export.cancel.load(std::sync::atomic::Ordering::Relaxed));
    reply.send(Ok(3)).expect("the grid waits");

    assert_eq!(label("grid-status", cx).as_deref(), Some("3 rows exported"));
    assert!(shown("export-rows", cx));
}

#[gpui_kit::test]
fn the_filter_button_hides_the_fields(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    click("filter-rows", cx);
    assert!(!shown("grid-where", cx));

    click("filter-rows", cx);
    assert!(shown("grid-where", cx));
}

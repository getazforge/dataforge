//! How long the columns stay laid out: over the rows read again, the next opening of the
//! table, and the next result.

use df_core::workspace::{SavedColumn, TableKey, WorkspaceStore};
use gpui_kit::component::table::TableSelection;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};

use super::GridPanel;
use super::copy_tests::{build, copy, select};
use super::layout_tests::{
    choose, columns, drag, drag_header, drag_separator, open, page, refilter, release, separator,
    set, show_table, width,
};
use super::tests::{click, shown};
use crate::backend::{Backend, BrowseCommand};
use crate::data_transfer::ExportSource;
use crate::project_store;
use crate::workspace::tests::Folder;

const PROJECT: &str = "Shop";

fn show_result(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) {
    let set = set(&["a", "b", "c"]);
    panel.update(cx, |panel, cx| panel.show_result(&set, cx));
    cx.run_until_parked();
}

/// Keeps the layouts of the grids in `folder`.
fn remember(folder: &Folder, cx: &mut TestAppContext) {
    let directory = folder.0.clone();
    cx.update(|cx| project_store::open(Some(directory), PROJECT, cx));
}

fn saved(folder: &Folder, table: &str) -> Vec<SavedColumn> {
    let key = TableKey {
        data_source: "fixture".into(),
        schema: "s".into(),
        table: table.into(),
    };
    let store = WorkspaceStore::new(&folder.0);
    store.load_columns(PROJECT, &key).expect("the file is read")
}

#[gpui_kit::test]
fn a_filter_and_a_refresh_keep_the_layout(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    choose("column-0", "hide-column", cx);
    drag_header("column-0", "column-1", cx);
    drag_separator(0, 30., cx);
    let wide = width(&panel, 0, cx);

    refilter(&["a", "b", "c", "d"], &mut commands, cx);
    assert_eq!(columns(&panel, cx), "c b d");
    assert_eq!(width(&panel, 0, cx), wide);

    click("reload-rows", cx);
    // The refresh is a page read; a column was added on the server meanwhile.
    assert!(commands.next().is_none());
    let Some(BrowseCommand::GotoRow(_, reply)) = commands.pages.pop() else {
        panic!("expected the rows to be read");
    };
    let names = ["a", "new", "b", "c", "d"];
    reply.send(Ok(page(&names))).expect("the grid waits");
    assert_eq!(columns(&panel, cx), "c b d new");
}

#[gpui_kit::test]
fn each_table_opens_as_it_was_left(cx: &mut TestAppContext) {
    let folder = Folder::new("columns-remembered");
    remember(&folder, cx);
    let (panel, mut commands, cx) = open(cx);
    assert!(saved(&folder, "t").is_empty());
    choose("column-1", "hide-column", cx);
    choose("column-2", "pin-column", cx);
    drag_separator(1, 25., cx);
    let wide = width(&panel, 1, cx);

    let names = ["b", "x", "a", "c", "d"];
    show_table("other", &["a", "b", "c", "d"], &panel, &mut commands, cx);
    assert_eq!(columns(&panel, cx), "a b c d");
    show_table("t", &names, &panel, &mut commands, cx);

    assert_eq!(columns(&panel, cx), "d a c x");
    assert_eq!(width(&panel, 1, cx), wide);
    assert!(saved(&folder, "other").is_empty());

    choose("column-0", "reset-columns", cx);
    assert_eq!(columns(&panel, cx), "b x a c d");
    assert!(saved(&folder, "t").is_empty(), "the default is not stored");
}

#[gpui_kit::test]
fn a_width_is_saved_once_the_button_is_released(cx: &mut TestAppContext) {
    let folder = Folder::new("columns-width");
    remember(&folder, cx);
    let (_panel, _commands, cx) = open(cx);
    let from = separator(0, cx);
    let to = from + point(px(50.), px(0.));

    drag(from, to, cx);
    cx.run_until_parked();
    assert!(saved(&folder, "t").is_empty());
    release(to, cx);

    let widths: Vec<_> = saved(&folder, "t").iter().map(|c| c.width).collect();
    assert!(widths[0].is_some());
    assert_eq!(widths[1..], [None; 3], "only the one the user resized");
}

#[gpui_kit::test]
fn a_result_keeps_its_layout_until_the_next_one(cx: &mut TestAppContext) {
    let folder = Folder::new("columns-result");
    remember(&folder, cx);
    let (backend, _received) = Backend::fake();
    let (panel, cx) = build(backend, cx);
    assert!(!shown("columns", cx));
    show_result(&panel, cx);
    choose("column-0", "hide-column", cx);
    drag_header("column-0", "column-1", cx);
    assert_eq!(columns(&panel, cx), "c b");

    select(&panel, TableSelection::Row(1), cx);
    assert_eq!(copy(cx), "c\tb\nc2\tb2\n");
    let file = panel.read_with(cx, |panel, cx| panel.table.read(cx).delegate().exported());
    let Some(ExportSource::Result(_, held)) = file else {
        panic!("expected a result");
    };
    let names: Vec<_> = held.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"], "a file has all");

    show_result(&panel, cx);
    assert_eq!(columns(&panel, cx), "a b c");
    let store = WorkspaceStore::new(&folder.0);
    assert!(!store.is_saved(PROJECT), "a result is not remembered");
}

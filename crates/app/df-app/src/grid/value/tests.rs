//! The value panel beside the grid, against the fake backend.

use df_core::CoreError;
use df_core::grid::{RowId, Window as RowWindow};
use df_core::value_panel::{CHUNK_SIZE, Content, Part};
use df_core::workspace::{SavedDock, WorkspaceStore};
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Focusable, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, point, px,
};

use crate::backend::{BrowseCommand, Page, ValueAt};
use crate::grid::GridPanel;
use crate::grid::edit_tests::{Reply, change, open_on, press, select};
use crate::grid::tests::{Commands, click, label, sent, shown};
use crate::project_store;
use crate::workspace::tests::Folder;

const SHOW: &str = "shift-enter";
const JSON: &str = r#"{"a":[1,"é"]}"#;
const FORMATTED: &str = "{\n  \"a\": [\n    1,\n    \"é\"\n  ]\n}";

/// More lines than a screen has, and more characters than a part.
fn long() -> String {
    "0123456789abcde\n".repeat(6_000)
}

/// `(id, doc, body, data)`, keyed by `id`.
fn page() -> Page {
    let columns = [
        ("id", "int4"),
        ("doc", "jsonb"),
        ("body", "text"),
        ("data", "bytea"),
    ];
    let row = |values: [Option<&str>; 4]| values.map(|v| v.map(str::to_owned)).to_vec();
    let mut page = Page::from(RowWindow {
        columns: columns
            .map(|(name, type_name)| Column {
                name: name.into(),
                type_name: type_name.into(),
            })
            .to_vec(),
        rows: vec![
            row([Some("7"), Some(JSON), Some(&long()), Some("\\x004142")]),
            row([Some("8"), None, Some("short"), None]),
        ],
        first_row: 0,
        has_more: false,
    });
    page.key = vec!["id".into()];
    page
}

fn open(cx: &mut TestAppContext) -> (Entity<GridPanel>, Commands, &mut VisualTestContext) {
    open_on(Engine::Postgres, page(), cx)
}

fn text(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    panel.read_with(cx, |panel, cx| {
        let (pane, _) = panel.value.as_ref().expect("the panel is open");
        pane.read(cx).text.read(cx).value().to_string()
    })
}

fn in_panel(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let pane = panel.read(cx).value.as_ref();
        pane.is_some_and(|(pane, _)| pane.focus_handle(cx).is_focused(window))
    })
}

/// Draws until nothing more is read, as an idle window does.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn scroll_to_end(panel: &Entity<GridPanel>, cx: &mut VisualTestContext) {
    panel.update(cx, |panel, cx| {
        let (pane, _) = panel.value.as_ref().expect("the panel is open");
        let text = pane.read(cx).text.clone();
        text.update(cx, |text, cx| {
            text.set_scroll_offset(point(px(0.), px(-1e7)), cx);
        });
    });
    settle(cx);
}

fn asked(commands: &mut Commands) -> (Option<ValueAt>, Reply<Part>) {
    let BrowseCommand::ReadValue(at, reply) = sent(commands) else {
        panic!("expected a part of the value to be read");
    };
    (at, reply)
}

fn part(range: std::ops::Range<usize>, more: bool) -> Part {
    Part {
        content: Content::Text(long()[range].to_owned()),
        size: long().len() as u64,
        more,
    }
}

#[gpui_kit::test]
fn the_shortcut_goes_to_the_value_and_closes_it_there(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 1, cx);
    press(SHOW, cx);
    assert_eq!(text(&panel, cx), FORMATTED);
    assert_eq!(label("value-column", cx).as_deref(), Some("doc"));
    assert_eq!(label("value-size", cx).as_deref(), Some("13 characters"));
    assert!(in_panel(&panel, cx));

    // Back in the cells it stays and follows them.
    press("escape", cx);
    assert!(!in_panel(&panel, cx));
    press("left", cx);
    assert_eq!(text(&panel, cx), "7");
    press(SHOW, cx);
    assert!(in_panel(&panel, cx));
    // What the grid does with its keys is not done from the text.
    press("enter", cx);
    assert!(!shown("grid-editor", cx));

    press(SHOW, cx);
    assert!(!shown("value-pane", cx));
    press("enter", cx);
    assert!(shown("grid-editor", cx));
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn the_toolbar_and_the_menu_open_it_and_leave_the_keyboard_in_the_cells(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    // With nothing selected it starts at the first cell.
    click("value-toggle", cx);
    assert_eq!(text(&panel, cx), "7");
    assert!(!in_panel(&panel, cx));
    click("value-toggle", cx);
    assert!(!shown("value-pane", cx));

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click("cell-1-2", cx);
    });
    click("value-panel", cx);
    assert_eq!(text(&panel, cx), "short");
    assert!(!in_panel(&panel, cx));
    click("value-close", cx);
    assert!(!shown("value-pane", cx));
}

#[gpui_kit::test]
fn a_long_value_is_read_in_parts_as_it_is_scrolled(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    let half = CHUNK_SIZE as usize;
    select(&panel, 0, 2, cx);
    press(SHOW, cx);
    assert_eq!(label("value-size", cx).as_deref(), Some("Loading…"));
    let (at, reply) = asked(&mut commands);
    let expected = ValueAt {
        schema: "s".into(),
        table: "t".into(),
        row: RowId(vec![("id".into(), "7".into())]),
        column: "body".into(),
    };
    assert_eq!(at, Some(expected));
    reply.send(Ok(part(0..half, true))).expect("it waits");
    settle(cx);
    assert_eq!(text(&panel, cx).len(), half);
    let size = label("value-size", cx);
    assert_eq!(size.as_deref(), Some("65536 of 96000 characters"));
    assert!(commands.next().is_none());

    scroll_to_end(&panel, cx);
    let (at, reply) = asked(&mut commands);
    assert_eq!(at, None);
    // One at a time.
    assert!(commands.next().is_none());
    let part = part(half..long().len(), false);
    reply.send(Ok(part)).expect("it waits");
    settle(cx);
    assert_eq!(text(&panel, cx), long());
    assert_eq!(label("value-size", cx).as_deref(), Some("96000 characters"));
    scroll_to_end(&panel, cx);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn another_cell_cancels_the_read(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 2, cx);
    click("value-toggle", cx);
    let (_, reply) = asked(&mut commands);
    assert!(!reply.is_closed());
    select(&panel, 1, 2, cx);
    assert!(reply.is_closed());
    assert_eq!(text(&panel, cx), "short");

    select(&panel, 0, 2, cx);
    let (_, reply) = asked(&mut commands);
    click("value-close", cx);
    assert!(reply.is_closed());
}

#[gpui_kit::test]
fn a_value_the_core_cannot_read_is_the_grids(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 2, cx);
    click("value-toggle", cx);
    let (_, reply) = asked(&mut commands);
    let refused = CoreError::UnexpectedResult("no session".into());
    reply.send(Err(refused)).expect("it waits");
    settle(cx);
    let size = label("value-size", cx);
    assert_eq!(size.as_deref(), Some("65536 of 96000 characters"));
    scroll_to_end(&panel, cx);
    assert_eq!(text(&panel, cx), long());
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn a_part_that_fails_says_why_and_is_not_asked_again(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 0, 2, cx);
    click("value-toggle", cx);
    let (_, reply) = asked(&mut commands);
    let first = part(0..CHUNK_SIZE as usize, true);
    reply.send(Ok(first)).expect("it waits");
    settle(cx);
    scroll_to_end(&panel, cx);
    let (_, reply) = asked(&mut commands);
    let gone = CoreError::UnexpectedResult("the row was deleted".into());
    reply.send(Err(gone)).expect("it waits");
    settle(cx);
    let error = label("value-error", cx).expect("the failure shows");
    assert!(error.contains("the row was deleted"), "{error}");
    scroll_to_end(&panel, cx);
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn a_result_and_a_table_without_a_key_show_what_the_grid_has(cx: &mut TestAppContext) {
    let mut keyless = page();
    keyless.key.clear();
    let (panel, mut commands, cx) = open_on(Engine::Postgres, keyless, cx);
    select(&panel, 0, 2, cx);
    click("value-toggle", cx);
    settle(cx);
    assert_eq!(text(&panel, cx).len(), CHUNK_SIZE as usize);

    let window = page().window;
    let result = RowSet {
        columns: window.columns,
        rows: window.rows,
        has_more: false,
    };
    panel.update(cx, |panel, cx| panel.show_result(&result, cx));
    select(&panel, 0, 2, cx);
    settle(cx);
    assert_eq!(text(&panel, cx).len(), CHUNK_SIZE as usize);
    scroll_to_end(&panel, cx);
    assert_eq!(text(&panel, cx), long());
    assert!(commands.next().is_none());
}

#[gpui_kit::test]
fn null_bytes_and_a_pending_change_show_as_what_they_are(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    select(&panel, 1, 1, cx);
    click("value-toggle", cx);
    assert_eq!(label("value-word", cx).as_deref(), Some("NULL"));

    select(&panel, 0, 3, cx);
    assert!(!shown("value-word", cx));
    let hex = text(&panel, cx);
    assert!(hex.starts_with("00000000  00 41 42 "), "{hex}");
    assert!(hex.ends_with(".AB\n"), "{hex}");
    assert_eq!(label("value-size", cx).as_deref(), Some("3 B"));
    assert!(!shown("value-wrap", cx), "rows of hex do not wrap");

    select(&panel, 1, 2, cx);
    change("typed", 1, &mut commands, cx);
    select(&panel, 1, 2, cx);
    assert_eq!(text(&panel, cx), "typed");
}

#[gpui_kit::test]
fn json_switches_to_its_raw_text_and_is_copied_whole(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, 0, 1, cx);
    click("value-toggle", cx);
    click("value-format", cx);
    assert_eq!(text(&panel, cx), JSON);
    // The choice stays for the next cells.
    select(&panel, 0, 0, cx);
    assert!(!shown("value-format", cx));
    select(&panel, 0, 1, cx);
    assert_eq!(text(&panel, cx), JSON);
    click("value-format", cx);
    assert_eq!(text(&panel, cx), FORMATTED);

    click("value-wrap", cx);
    click("value-copy", cx);
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied(cx).as_deref(), Some(JSON));
    // Also what was not read yet.
    select(&panel, 0, 2, cx);
    click("value-copy", cx);
    assert_eq!(copied(cx), Some(long()));
}

#[gpui_kit::test]
fn the_keyboard_reaches_the_buttons_from_the_text(cx: &mut TestAppContext) {
    let (panel, _commands, cx) = open(cx);
    select(&panel, 0, 1, cx);
    press(SHOW, cx);
    settle(cx);
    // Back over Close, Copy and Wrap.
    for _ in 0..4 {
        press("shift-tab", cx);
    }
    assert!(!in_panel(&panel, cx));
    press("space", cx);
    // A button acts when the key is let go.
    let keystroke = Keystroke::parse("space").expect("a key");
    cx.simulate_event(KeyUpEvent { keystroke });
    assert_eq!(text(&panel, cx), JSON);
    for _ in 0..4 {
        press("tab", cx);
    }
    assert!(in_panel(&panel, cx));
    press("shift-tab", cx);
    press("escape", cx);
    assert!(shown("value-pane", cx) && !in_panel(&panel, cx));
}

#[gpui_kit::test]
fn a_new_grid_has_it_as_the_last_one_was_left(cx: &mut TestAppContext) {
    let folder = Folder::new("value-panel");
    let directory = folder.0.clone();
    cx.update(|cx| project_store::open(Some(directory), "Shop", cx));
    let saved = || {
        let store = WorkspaceStore::new(&folder.0);
        store.load_value_panel("Shop").expect("the file is read")
    };
    {
        let (panel, _commands, cx) = open(cx);
        select(&panel, 0, 1, cx);
        click("value-toggle", cx);
        settle(cx);
        let sizes = panel.read_with(cx, |panel, cx| {
            let (pane, _) = panel.value.as_ref().expect("the panel is open");
            pane.read(cx).sizes.clone()
        });
        cx.update(|window, cx| {
            sizes.update(cx, |sizes, cx| sizes.resize_panel(1, px(300.), window, cx));
        });
        cx.run_until_parked();
    }
    let left = |open| Some(SavedDock { size: 300., open });
    assert_eq!(saved(), left(true));

    let (panel, _commands, cx) = open(cx);
    assert!(shown("value-pane", cx));
    assert!(!in_panel(&panel, cx));
    select(&panel, 0, 0, cx);
    assert_eq!(text(&panel, cx), "7");
    click("value-close", cx);
    assert_eq!(saved(), left(false));
}

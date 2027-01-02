//! The editor's context menu, opened with a right-click on the text, and the keys of the
//! commands it shares.

use gpui_kit::component::input::EditorState;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    ClipboardItem, Entity, Modifiers, MouseButton, Role, TestAppContext, VisualTestContext, point,
    px,
};

use super::reformat_tests::{press, select, selection, text};
use super::tests::sent;
use crate::backend::QueryCommand;
use crate::explorer::tests::{Commands, click, label};
use crate::palette::tests::open as open_listing;
use crate::workspace::Workspace;
use crate::workspace::tests::write;

/// A window whose explorer lists `sales.orders`, with `sql` in its console.
fn open<'a>(
    sql: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<EditorState>,
    Commands,
    &'a mut VisualTestContext,
) {
    let (workspace, commands, cx) = open_listing(cx);
    write(&workspace, sql, cx);
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    (workspace, editor, commands, cx)
}

/// Right-clicks in front of the character at `offset`.
fn right_click(offset: usize, editor: &Entity<EditorState>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let at = editor.read_with(cx, |editor, _| {
        let bounds = editor.range_to_bounds(&(offset..offset));
        let bounds = bounds.expect("the text is on screen");
        point(bounds.left() + px(1.), bounds.center().y)
    });
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// The titles of the open menu, and whether each can be chosen.
fn items(cx: &mut VisualTestContext) -> Vec<(String, bool)> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        items
            .iter()
            .filter_map(|item| Some((item.label()?.to_owned(), item.disabled() != Some(true))))
            .collect()
    })
}

fn enabled(cx: &mut VisualTestContext) -> Vec<String> {
    let items = items(cx).into_iter();
    items
        .filter_map(|(title, enabled)| enabled.then_some(title))
        .collect()
}

/// Clicks an item by its title, for one whose id a button of the toolbar has too.
fn choose(title: &str, cx: &mut VisualTestContext) {
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        let item = items.iter().find(|item| item.label() == Some(title));
        item.expect("the item is in the menu").bounds().center()
    });
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// The statement the console sent to run.
fn ran(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<String> {
    match sent(commands, cx)? {
        QueryCommand::Run { sql, .. } => Some(sql),
        _ => None,
    }
}

#[gpui_kit::test]
fn the_menu_follows_the_caret_and_the_selection(cx: &mut TestAppContext) {
    let (_, editor, _commands, cx) = open("select  1  from sales.orders", cx);

    // Between blanks there is no name, and nothing to copy.
    right_click(10, &editor, cx);
    assert_eq!(
        enabled(cx),
        [
            "Execute",
            "Run script",
            "Explain",
            "Explain Analyzed",
            "Paste",
            "Select all",
            "Reformat code",
            "Comment with line comment",
            "Duplicate line or selection",
            "Join lines",
            "Query history",
            "Settings"
        ]
    );
    press("escape", cx);

    // On a listed table.
    right_click(24, &editor, cx);
    let offered = enabled(cx);
    for title in ["Go to definition", "Find usages"] {
        assert!(offered.contains(&title.to_owned()), "{title}");
    }
    assert!(!offered.contains(&"Copy".to_owned()));
    press("escape", cx);

    // Inside a selection, which stays.
    select(0..9, &editor, cx);
    right_click(3, &editor, cx);
    assert_eq!(selection(&editor, cx), 0..9);
    let offered = enabled(cx);
    for title in [
        "Execute selection",
        "Reformat selection",
        "Cut",
        "Copy",
        "Toggle case",
    ] {
        assert!(offered.contains(&title.to_owned()), "{title}");
    }
}

#[gpui_kit::test]
fn a_right_click_runs_the_statement_under_it(cx: &mut TestAppContext) {
    let (_, editor, mut commands, cx) = open("select 1;\nselect 2", cx);

    right_click(12, &editor, cx);
    click("execute".into(), cx);
    assert_eq!(ran(&mut commands, cx).as_deref(), Some("select 2"));

    right_click(12, &editor, cx);
    click("run_script".into(), cx);
    assert_eq!(
        ran(&mut commands, cx).as_deref(),
        Some("select 1;\nselect 2")
    );

    select(0..8, &editor, cx);
    right_click(3, &editor, cx);
    click("execute".into(), cx);
    assert_eq!(ran(&mut commands, cx).as_deref(), Some("select 1"));

    right_click(3, &editor, cx);
    choose("Explain", cx);
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Explain { .. })
    ));
}

#[gpui_kit::test]
fn the_clipboard_items_act_on_the_selection(cx: &mut TestAppContext) {
    let (_, editor, _commands, cx) = open("select one, two", cx);
    let clipboard = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|i| i.text());

    select(7..10, &editor, cx);
    right_click(8, &editor, cx);
    click("copy".into(), cx);
    assert_eq!(clipboard(cx).as_deref(), Some("one"));

    right_click(8, &editor, cx);
    click("cut".into(), cx);
    assert_eq!(text(&editor, cx), "select , two");

    cx.write_to_clipboard(ClipboardItem::new_string("three".into()));
    right_click(7, &editor, cx);
    click("paste".into(), cx);
    assert_eq!(text(&editor, cx), "select three, two");

    right_click(3, &editor, cx);
    click("select-all".into(), cx);
    assert_eq!(selection(&editor, cx), 0..17);
}

#[gpui_kit::test]
fn the_editing_items_change_the_text_and_keep_the_focus(cx: &mut TestAppContext) {
    let (_, editor, _commands, cx) = open("SELECT 1", cx);

    for (item, edited) in [
        ("reformat_code", "select 1"),
        ("toggle_line_comment", "-- SELECT 1"),
        ("duplicate_line", "SELECT 1\nSELECT 1"),
    ] {
        right_click(3, &editor, cx);
        click(item.into(), cx);
        assert_eq!(text(&editor, cx), edited, "{item}");
        // The editor has the focus again, so the next key is its own.
        press("secondary-z", cx);
        assert_eq!(text(&editor, cx), "SELECT 1", "{item}");
    }

    select(0..6, &editor, cx);
    right_click(3, &editor, cx);
    click("toggle_case".into(), cx);
    assert_eq!(text(&editor, cx), "select 1");
}

#[gpui_kit::test]
fn go_to_definition_selects_the_table_in_the_explorer(cx: &mut TestAppContext) {
    let (workspace, editor, _commands, cx) = open("select o.id from sales.orders o", cx);
    let selected = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let explorer = workspace.explorer().read(cx);
            explorer.selected_node(cx).map(|node| node.name.clone())
        })
    };
    assert_eq!(selected(cx).as_deref(), Some("sales"));

    right_click(9, &editor, cx);
    click("go_to_definition".into(), cx);
    assert_eq!(selected(cx).as_deref(), Some("orders"));
}

#[gpui_kit::test]
fn the_chords_run_go_to_definition_and_find_usages(cx: &mut TestAppContext) {
    let (workspace, editor, mut commands, cx) =
        open("select id from sales.orders where id = 1", cx);

    press("secondary-enter", cx);
    assert_eq!(
        ran(&mut commands, cx).as_deref(),
        Some("select id from sales.orders where id = 1")
    );
    assert_eq!(
        text(&editor, cx),
        "select id from sales.orders where id = 1"
    );

    select(8..8, &editor, cx);
    press("alt-f7", cx);
    assert_eq!(label("find-count", cx).as_deref(), Some("1/2"));
    press("escape", cx);

    select(24..24, &editor, cx);
    press("secondary-b", cx);
    let node = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).selected_node(cx).cloned()
    });
    assert_eq!(node.expect("a node").name, "orders");
}

#[gpui_kit::test]
fn query_history_opens_from_the_menu(cx: &mut TestAppContext) {
    let (_, editor, _commands, cx) = open("select 1", cx);

    right_click(3, &editor, cx);
    click("query-history".into(), cx);

    assert!(crate::explorer::tests::dialog_open(cx));
}

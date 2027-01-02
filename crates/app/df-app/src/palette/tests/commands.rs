use df_core::commands::{self, Command as RegisteredCommand};
use df_core::keymap::Action;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

use super::{chord, command_enabled, highlighted, keys, labels, open, select_orders, type_in};
use crate::explorer::tests::{SEP, click, dialog_open, label, press};
use crate::workspace::tests::enabled_commands;

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui_kit::test]
fn commands_are_enabled_as_the_selection_allows(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    // The schema clicked to list it is selected.
    assert_eq!(
        enabled_commands(&workspace, cx),
        [
            "New query",
            "New table",
            "Copy name",
            "Diagram",
            "Full-text search",
            "Bookmark",
            "Generate DDL",
            "Import",
            "Dump…",
            "Restore…",
            "Compare structure…",
            "Refresh",
            "Rename",
            "Drop",
            "Execute",
            "Run script",
            "Explain",
            "Explain Analyzed",
            "Find",
            "Replace",
            "Complete code",
            "Reformat code",
            "New",
            "Sessions",
            "Find object",
            "Find action",
            "Comment with line comment",
            "Duplicate line or selection",
            "Join lines",
            "Toggle case",
            "Split right",
            "Split down",
            "Data sources",
            "Settings",
            "Quit",
            "About DataForge",
            "Explorer",
            "Output"
        ]
    );

    // The palette draws them so.
    assert!(command_enabled("New table", cx));
    assert!(!command_enabled("Truncate", cx));

    select_orders(&mut commands, cx);
    assert_eq!(
        enabled_commands(&workspace, cx),
        [
            "Open data",
            "New query",
            "Edit table",
            "Copy name",
            "Copy qualified name",
            "Quick documentation",
            "Find usages",
            "Full-text search",
            "Bookmark",
            "Generate DDL",
            "Export",
            "Import",
            "Copy to…",
            "Compare data…",
            "Refresh",
            "Rename",
            "Truncate",
            "Drop",
            "Execute",
            "Run script",
            "Explain",
            "Explain Analyzed",
            "Find",
            "Replace",
            "Complete code",
            "Reformat code",
            "New",
            "Sessions",
            "Find object",
            "Find action",
            "Comment with line comment",
            "Duplicate line or selection",
            "Join lines",
            "Toggle case",
            "Split right",
            "Split down",
            "Data sources",
            "Settings",
            "Quit",
            "About DataForge",
            "Explorer",
            "Output"
        ]
    );

    // A folder is not an object.
    click(format!("0{SEP}g{SEP}sales{SEP}tables").into(), cx);
    assert_eq!(
        enabled_commands(&workspace, cx),
        [
            "Execute",
            "Run script",
            "Explain",
            "Explain Analyzed",
            "Find",
            "Replace",
            "Complete code",
            "Reformat code",
            "New",
            "Sessions",
            "Find object",
            "Find action",
            "Comment with line comment",
            "Duplicate line or selection",
            "Join lines",
            "Toggle case",
            "Split right",
            "Split down",
            "Data sources",
            "Settings",
            "Quit",
            "About DataForge",
            "Explorer",
            "Output"
        ]
    );
}

#[gpui_kit::test]
fn an_empty_query_lists_the_registry_in_the_cores_order(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    keys(&chord(Action::FindAction), cx);

    let titles: Vec<&str> = commands::commands()
        .iter()
        .map(RegisteredCommand::title)
        .collect();
    let drawn = labels(cx);
    // The list only draws the rows on screen.
    assert!(drawn.len() > 5);
    assert_eq!(drawn, titles[..drawn.len()]);
    // Up skips the disabled rows and wraps around to the last enabled one.
    keys("up", cx);
    assert_eq!(highlighted(cx).as_deref(), Some("Output"));
}

#[gpui_kit::test]
fn up_down_and_enter_run_the_highlighted_command(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    select_orders(&mut commands, cx);

    keys(&chord(Action::FindAction), cx);
    type_in("copy", cx);
    assert_eq!(highlighted(cx).as_deref(), Some("Copy name"));
    keys("down", cx);
    assert_eq!(highlighted(cx).as_deref(), Some("Copy qualified name"));
    keys("down up", cx);
    keys("enter", cx);

    assert!(!dialog_open(cx));
    assert_eq!(clipboard(cx).as_deref(), Some("sales.orders"));
}

#[gpui_kit::test]
fn each_query_starts_at_its_first_enabled_result(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    // With the schema selected, the second row is the first enabled one of them all.
    keys(&chord(Action::FindAction), cx);
    assert_eq!(highlighted(cx).as_deref(), Some("New query"));
    // Here the second row is enabled too, but it is not the first.
    type_in("r", cx);

    assert_eq!(highlighted(cx).as_deref(), Some("Restore…"));
}

#[gpui_kit::test]
fn a_click_runs_a_command(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    select_orders(&mut commands, cx);

    keys(&chord(Action::FindAction), cx);
    type_in("copy name", cx);
    let row = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_by_label("Copy name").bounds().center()
    });
    cx.simulate_click(row, Modifiers::none());
    cx.run_until_parked();

    assert_eq!(clipboard(cx).as_deref(), Some("orders"));
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn a_used_command_moves_up_among_equal_matches(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    let find = |cx: &mut VisualTestContext| {
        keys(&chord(Action::FindAction), cx);
        type_in("find", cx);
        let found = labels(cx);
        keys("escape", cx);
        found
    };
    assert_eq!(
        find(cx),
        ["Find", "Find usages", "Find object", "Find action"]
    );

    keys(&chord(Action::FindAction), cx);
    type_in("find action", cx);
    // Find action opens the commands again, and counts as used.
    keys("enter", cx);
    assert!(dialog_open(cx));
    keys("escape", cx);

    assert_eq!(
        find(cx),
        ["Find", "Find action", "Find usages", "Find object"]
    );
}

#[gpui_kit::test]
fn drop_opens_the_menus_confirmation_and_sends_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    select_orders(&mut commands, cx);

    keys(&chord(Action::FindAction), cx);
    type_in("drop", cx);
    keys("enter", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table sales.orders")
    );
    assert!(commands.try_recv().is_err());
    // The palette does not open over a confirmation.
    keys(&chord(Action::FindAction), cx);
    assert!(labels(cx).is_empty());
    press("confirm-cancel", cx);
    assert!(!dialog_open(cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn execute_runs_the_active_consoles_statement(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    keys(&chord(Action::FindAction), cx);
    type_in("execute", cx);
    keys("enter", cx);

    assert!(matches!(
        commands.try_recv(),
        Ok(crate::backend::Command::Query(_))
    ));
}

//! Undo, redo and the clipboard's commands of the Edit menu, on what has the focus.

use df_core::commands::commands;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};

use super::tests::{choose, editor_text, enabled, open_menu};
use crate::focus::EditCommand;
use crate::palette::tests::{keys, run_command, type_in};
use crate::workspace::Workspace;
use crate::workspace::tests::{open, write};

/// The titles of the Edit menu's first group that can be chosen now.
pub(crate) fn offered(cx: &mut VisualTestContext) -> Vec<&'static str> {
    open_menu("Edit", cx);
    let edits = commands()
        .iter()
        .filter(|command| EditCommand::of(command).is_some());
    let offered = edits
        .map(|command| command.title())
        .filter(|title| enabled(title, cx))
        .collect();
    keys("escape", cx);
    offered
}

pub(crate) fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Gives the console the focus with its first `selected` bytes selected.
fn select_in_console(workspace: &Entity<Workspace>, selected: usize, cx: &mut VisualTestContext) {
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.focus(window, cx);
            editor.set_selected_range(0..selected, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_edit_items_act_on_the_focused_console(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, "select 1", cx);
    select_in_console(&workspace, 0, cx);
    assert_eq!(offered(cx), ["Undo", "Redo", "Paste"]);
    select_in_console(&workspace, 6, cx);
    assert_eq!(offered(cx), ["Undo", "Redo", "Cut", "Copy", "Paste"]);

    choose("Edit", "copy", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("select"));
    choose("Edit", "cut", cx);
    assert_eq!(editor_text(&workspace, cx), " 1");
    choose("Edit", "undo", cx);
    assert_eq!(editor_text(&workspace, cx), "select 1");
    choose("Edit", "redo", cx);
    assert_eq!(editor_text(&workspace, cx), " 1");
    choose("Edit", "paste", cx);
    assert_eq!(editor_text(&workspace, cx), "select 1");

    run_command("Undo", cx);
    assert_eq!(
        editor_text(&workspace, cx),
        " 1",
        "the palette does the same"
    );
}

#[gpui_kit::test]
fn the_edit_items_act_on_the_focused_field(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    write(&workspace, "select 1", cx);
    select_in_console(&workspace, 0, cx);
    // The find bar's field takes the focus.
    choose("Edit", "find", cx);
    type_in("orders", cx);
    assert_eq!(offered(cx), ["Undo", "Redo", "Paste"]);

    keys("secondary-a", cx);
    choose("Edit", "cut", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("orders"));
    assert_eq!(offered(cx), ["Undo", "Redo", "Paste"]);
    choose("Edit", "undo", cx);
    keys("secondary-a", cx);
    cx.write_to_clipboard(ClipboardItem::new_string("other".into()));
    choose("Edit", "copy", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("orders"));
    assert_eq!(editor_text(&workspace, cx), "select 1");
}

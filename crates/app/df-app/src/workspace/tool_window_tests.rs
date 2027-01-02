//! The commands of the tool windows, from the keys, the palette and the menu.

use df_core::keymap::{Action, Keymap};
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Role, TestAppContext, VisualTestContext};

use super::Workspace;
use super::tests::{Folder, click, open, open_in, shown};
use crate::backend::Backend;
use crate::explorer::tests::dialog_open;
use crate::main_menu::tests::open_menu;
use crate::palette::tests::{command_enabled, keys, run_command};
use crate::preferences;
use crate::shortcuts::keystrokes;

const EXPLORER: DockPlacement = DockPlacement::Left;
const FILES: DockPlacement = DockPlacement::Right;
const OUTPUT: DockPlacement = DockPlacement::Bottom;

/// The keystroke of a tool window's default shortcut, which differs on macOS.
fn default_keys(action: Action) -> String {
    let shortcut = Keymap::base().shortcut(action);
    keystrokes(shortcut.expect("every tool window has default keys"))
}

/// Whether the dock is open and whether it has the focus.
fn state(
    workspace: &Entity<Workspace>,
    dock: DockPlacement,
    cx: &mut VisualTestContext,
) -> (bool, bool) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let workspace = workspace.read(cx);
        let panel = match dock {
            EXPLORER => workspace.explorer.focus_handle(cx),
            FILES => workspace.files.as_ref().expect("files").focus_handle(cx),
            _ => workspace.output.focus_handle(cx),
        };
        let open = workspace.dock_area.read(cx).is_dock_open(dock);
        (open, open && panel.contains_focused(window, cx))
    })
}

#[gpui_kit::test]
fn the_keys_open_and_focus_a_window_and_hide_the_focused_one(cx: &mut TestAppContext) {
    let folder = Folder::new("tool-windows");
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);

    for (action, dock, open) in [
        (Action::Explorer, EXPLORER, true),
        (Action::Files, FILES, false),
        (Action::Output, OUTPUT, true),
    ] {
        let chord = &default_keys(action);
        assert_eq!(state(&workspace, dock, cx), (open, false), "{chord}");
        keys(chord, cx);
        assert_eq!(state(&workspace, dock, cx), (true, true), "{chord}");
        keys(chord, cx);
        assert_eq!(state(&workspace, dock, cx), (false, false), "{chord}");
        // With nothing else focused, the keys still arrive.
        keys(chord, cx);
        assert_eq!(state(&workspace, dock, cx), (true, true), "{chord}");
    }
    // One that is open behind another is focused, not hidden.
    keys(&default_keys(Action::Explorer), cx);
    assert_eq!(state(&workspace, EXPLORER, cx), (true, true));
    assert_eq!(state(&workspace, OUTPUT, cx), (true, false));
}

#[gpui_kit::test]
fn the_palette_and_the_menu_run_the_same_commands(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    // There are no query files without a configuration folder.
    assert!(!command_enabled("Files", cx));
    keys(&default_keys(Action::Files), cx);
    assert_eq!(shown(cx), [true, true, true]);

    run_command("Output", cx);
    assert_eq!(state(&workspace, OUTPUT, cx), (true, true));
    run_command("Output", cx);
    assert_eq!(state(&workspace, OUTPUT, cx), (false, false));

    open_menu("View", cx);
    keys("down right", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(Role::MenuItem);
        let listed = |title| items.iter().any(|item| item.label() == Some(title));
        assert!(["Explorer", "Files", "Output"].into_iter().all(listed));
    });
    keys("enter", cx);
    assert_eq!(state(&workspace, EXPLORER, cx), (true, true));
}

#[gpui_kit::test]
fn keys_the_user_gave_another_command_stay_that_commands(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.update(|_, cx| {
        let mut settings = preferences::get(cx).clone();
        // As a version without the tool windows' commands saved it.
        let taken = Keymap::base().shortcut(Action::Explorer);
        let taken = taken.map(|keys| keys.to_string());
        settings.shortcuts = [(Action::FindAction.id().to_owned(), taken)].into();
        preferences::set(settings, cx);
    });
    click("run", cx);

    keys(&default_keys(Action::Explorer), cx);

    assert!(dialog_open(cx));
}

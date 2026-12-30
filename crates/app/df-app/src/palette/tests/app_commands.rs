//! The application's own commands: the settings tab, About and the console's line edits.

use df_core::keymap::Action;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};

use super::{chord, command_enabled, keys, run_command};
use crate::settings_page::SettingsPanel;
use crate::workspace::Workspace;
use crate::workspace::tests::{open, write};

const LINE_EDITS: [&str; 4] = [
    "Comment with line comment",
    "Duplicate line or selection",
    "Join lines",
    "Toggle case",
];

fn click(id: impl Into<gpui_kit::ElementId>, cx: &mut VisualTestContext) {
    let id = id.into();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

/// The settings tab, if it is open, on screen and holds the focus.
fn focused_settings(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<SettingsPanel>> {
    cx.run_until_parked();
    let tab = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).settings_tab().cloned()
    })?;
    cx.update(|window, cx| {
        window.render_frame(cx);
        let shown = window.try_find("settings").is_some();
        let focused = tab.focus_handle(cx).contains_focused(window, cx);
        (shown && focused).then_some(tab)
    })
}

/// Runs `open_settings` twice, with a new console covering the tab in between.
fn opens_one_settings_tab(open_settings: impl Fn(&mut VisualTestContext), cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);

    open_settings(cx);
    let opened = focused_settings(&workspace, cx).expect("the tab is open and focused");
    click("new-console", cx);
    assert_eq!(focused_settings(&workspace, cx), None);
    open_settings(cx);

    assert_eq!(focused_settings(&workspace, cx), Some(opened));
}

#[gpui_kit::test]
fn the_settings_command_opens_one_tab_and_focuses_it_again(cx: &mut TestAppContext) {
    opens_one_settings_tab(|cx| run_command("Settings", cx), cx);
}

#[gpui_kit::test]
fn the_chord_opens_one_settings_tab_and_focuses_it_again(cx: &mut TestAppContext) {
    opens_one_settings_tab(|cx| keys(&chord(Action::Settings), cx), cx);
}

#[gpui_kit::test]
fn about_shows_the_version_of_the_package(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);

    run_command("About DataForge", cx);

    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let version = window.find("about-version");
        let expected = format!("Version {}", env!("CARGO_PKG_VERSION"));
        assert_eq!(version.label(), Some(expected.as_str()));
    });
}

#[gpui_kit::test]
fn the_line_edits_run_on_the_active_consoles_text(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    let edited = [
        "-- select a\nfrom t",
        "select a\nselect a\nfrom t",
        "select a from t",
        "SELECT a\nfrom t",
    ];
    for (title, edited) in LINE_EDITS.into_iter().zip(edited) {
        write(&workspace, "select a\nfrom t", cx);
        // Toggle case needs a selection; the other edits take the caret's line.
        if title == "Toggle case" {
            editor.update(cx, |editor, cx| editor.set_selected_range(0..6, cx));
        }

        run_command(title, cx);
        let text = editor.read_with(cx, |editor, _| editor.value().to_string());
        assert_eq!(text, edited, "{title}");

        // The console took the focus, so the next key is its own.
        keys("secondary-z", cx);
        let text = editor.read_with(cx, |editor, _| editor.value().to_string());
        assert_eq!(text, "select a\nfrom t", "{title}");
    }
}

#[gpui_kit::test]
fn the_line_edits_are_disabled_without_an_active_console(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for title in LINE_EDITS {
        assert!(command_enabled(title, cx), "{title}");
    }

    click(("close-console", 1u64), cx);

    for title in LINE_EDITS {
        assert!(!command_enabled(title, cx), "{title}");
    }
    assert!(command_enabled("Settings", cx));
}

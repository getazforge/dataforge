//! The application's own commands: the settings, About and the console's line edits.

use df_core::keymap::Action;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};

use super::{chord, command_enabled, keys, run_command};
use crate::windows::tests::window_called;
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

/// Whether the settings window is in front, with the keyboard.
fn settings_in_front(workspace: &Entity<Workspace>, main: &mut VisualTestContext) -> bool {
    let mut settings = window_called("Settings", main).expect("the window is open");
    let panel = workspace.read_with(main, |workspace, cx| {
        workspace.windows().read(cx).settings().cloned()
    });
    let panel = panel.expect("the window is open");
    settings.update(|window, cx| {
        window.render_frame(cx);
        let focus = panel.focus_handle(cx);
        window.is_window_active() && focus.contains_focused(window, cx)
    })
}

/// Runs `open_settings` twice, back in the main window in between.
fn opens_one_window(open_settings: impl Fn(&mut VisualTestContext), cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);

    open_settings(cx);
    cx.update(|window, _| window.activate_window());
    assert!(!settings_in_front(&workspace, cx));
    open_settings(cx);

    assert!(settings_in_front(&workspace, cx));
    assert_eq!(cx.windows().len(), 2);
}

#[gpui_kit::test]
fn the_settings_command_opens_one_window_and_shows_it_again(cx: &mut TestAppContext) {
    opens_one_window(|cx| run_command("Settings", cx), cx);
}

#[gpui_kit::test]
fn the_chord_opens_one_settings_window_and_shows_it_again(cx: &mut TestAppContext) {
    opens_one_window(|cx| keys(&chord(Action::Settings), cx), cx);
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

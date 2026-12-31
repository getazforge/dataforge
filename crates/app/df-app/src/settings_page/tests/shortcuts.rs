use df_core::keymap::{Action, Desktop, Keymap, Scheme, Shortcut};
use gpui_kit::component::WindowExt;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{Folder, click, open, open_settings, saved, show_page, shows};
use crate::palette::tests::{chord, keys, type_in};
use crate::preferences;
use crate::settings_page::shortcuts::shortcuts;
use crate::windows::tests::window_called;

fn label(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id)?.label().map(str::to_owned)
    })
}

fn dialogs(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn shortcut(text: &str) -> Shortcut {
    Shortcut::parse(text).expect("a shortcut")
}

fn bound(action: Action, cx: &mut VisualTestContext) -> Option<Shortcut> {
    cx.update(|_, cx| preferences::keymap(cx).shortcut(action))
}

/// Opens the page of the shortcuts, over the main window.
fn open_page(main: &mut VisualTestContext) -> VisualTestContext {
    let mut settings = open_settings(main);
    show_page("Shortcuts", &mut settings);
    settings
}

#[test]
fn shortcuts_are_found_by_name_by_key_and_by_stroke() {
    let keymap = Keymap::base().with(Action::Execute, Some(shortcut("Ctrl+K Ctrl+E")));
    let found = |query, stroke: Option<&str>| {
        let stroke = stroke.map(|stroke| shortcut(stroke).first);
        shortcuts(query, stroke, &keymap).map(|(_, found)| found)
    };
    assert_eq!(found("", None).concat().len(), Action::ALL.len());
    assert_eq!(
        found("reformat", None),
        [vec![Action::ReformatCode], vec![]]
    );
    // Alt is the same key everywhere.
    assert_eq!(
        found("alt+insert", None),
        [vec![Action::New], vec![Action::AddRow]]
    );
    for stroke in ["Ctrl+K", "Ctrl+E"] {
        assert_eq!(found("", Some(stroke)), [vec![Action::Execute], vec![]]);
    }
    assert_eq!(found("find", Some("Ctrl+K")), [vec![], vec![]]);
    assert_eq!(found("no such thing", None), [vec![], vec![]]);
}

#[gpui_kit::test]
fn the_page_is_searched_by_text_and_by_pressing_keys(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-search");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut open_page(&mut cx);
    assert!(shows("Execute", cx));

    click("shortcuts-search", cx);
    cx.update(|window, cx| window.input("reformat", cx));
    assert!(shows("Reformat code", cx));
    assert!(!shows("Execute", cx));
    cx.simulate_keystrokes("escape");
    assert!(shows("Execute", cx));

    click("shortcuts-by-keys", cx);
    keys("secondary-f", cx);
    assert!(shows("Find", cx));
    assert!(!shows("Execute", cx));
    // Escape empties it, and only then closes the window.
    keys("escape", cx);
    assert!(shows("Execute", cx));
}

#[gpui_kit::test]
fn new_keys_work_at_once_in_the_main_window_and_the_old_ones_stop(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-edit");
    let (_, mut main) = open(&folder, cx);
    let main = &mut main;
    let cx = &mut open_page(main);
    click("edit-find_action", cx);
    // Enter saves, and does nothing before there are keys.
    keys("enter", cx);
    assert!(dialogs(cx));
    keys("f9", cx);
    keys("enter", cx);

    assert!(!dialogs(cx));
    let f9 = Some("F9".to_owned());
    assert_eq!(
        saved(&folder).shortcuts,
        [("find_action".into(), f9)].into()
    );
    assert_eq!(label("Find action", cx).as_deref(), Some("Find action, F9"));
    cx.simulate_keystrokes("escape");
    keys(&chord(Action::FindAction), main);
    assert!(!dialogs(main));
    keys("f9", main);
    assert!(dialogs(main));
    // The palette shows the user's keys.
    type_in("find action", main);
    let shown = main.update(|window, cx| {
        window.render_frame(cx);
        window.find_all_by_label("F9").len()
    });
    assert_eq!(shown, 1);
}

#[gpui_kit::test]
fn two_strokes_run_a_command(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-two");
    let (_, mut main) = open(&folder, cx);
    let main = &mut main;
    let cx = &mut open_page(main);
    click("edit-settings", cx);
    click("two-strokes", cx);
    keys("secondary-k", cx);
    keys("secondary-s", cx);
    click("shortcut-save", cx);
    assert_eq!(bound(Action::Settings, cx), Some(shortcut("Ctrl+K Ctrl+S")));

    keys("escape", cx);
    assert!(window_called("Settings", main).is_none());
    main.update(|window, _| window.activate_window());
    keys("secondary-k secondary-s", main);
    assert!(window_called("Settings", main).is_some());
}

#[gpui_kit::test]
fn keys_in_use_are_named_and_taken_only_when_the_user_agrees(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-clash");
    let (_, mut main) = open(&folder, cx);
    let cx = &mut open_page(&mut main);
    let (find, refresh) = (bound(Action::Find, cx), bound(Action::Refresh, cx));

    click("edit-refresh", cx);
    keys("secondary-f", cx);
    assert_eq!(
        label("shortcut-trouble", cx).as_deref(),
        Some("Used by Find")
    );
    click("shortcut-save", cx);
    click("layout-cancel", cx);
    assert!(dialogs(cx));
    assert_eq!(bound(Action::Refresh, cx), refresh);

    click("shortcut-save", cx);
    click("layout-submit", cx);
    assert!(!dialogs(cx));
    assert_eq!(bound(Action::Refresh, cx), find);
    assert_eq!(bound(Action::Find, cx), None);

    // Its default is in use now, so the way back asks too.
    click("reset-find", cx);
    click("layout-submit", cx);
    assert_eq!(bound(Action::Find, cx), find);
    assert_eq!(bound(Action::Refresh, cx), None);
}

#[gpui_kit::test]
fn keys_that_edit_text_are_refused(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-fixed");
    let (_, mut main) = open(&folder, cx);
    let cx = &mut open_page(&mut main);

    click("edit-execute", cx);
    for (pressed, used_by) in [
        ("k", "Used by Typing and navigation"),
        ("secondary-c", "Used by Copy"),
    ] {
        keys(pressed, cx);
        assert_eq!(label("shortcut-trouble", cx).as_deref(), Some(used_by));
        keys("enter", cx);
        assert!(dialogs(cx));
    }
    assert!(saved(&folder).shortcuts.is_empty());
}

#[gpui_kit::test]
fn keys_are_removed_and_reset(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-reset");
    let (_, mut main) = open(&folder, cx);
    let main = &mut main;
    let cx = &mut open_page(main);
    let default = bound(Action::FindAction, cx);
    assert!(!shows("reset-shortcuts", cx));

    click("remove-find_action", cx);
    assert_eq!(bound(Action::FindAction, cx), None);
    keys(&chord(Action::FindAction), main);
    assert!(!dialogs(main));
    click("reset-find_action", cx);
    assert_eq!(bound(Action::FindAction, cx), default);
    assert!(saved(&folder).shortcuts.is_empty());

    click("remove-find_action", cx);
    click("remove-execute", cx);
    click("reset-shortcuts", cx);
    click("layout-submit", cx);
    assert!(saved(&folder).shortcuts.is_empty());
    keys(&chord(Action::FindAction), main);
    assert!(dialogs(main));
}

#[gpui_kit::test]
fn the_scheme_is_chosen_and_the_changes_stay(cx: &mut TestAppContext) {
    let folder = Folder::new("shortcuts-scheme");
    let (_, mut main) = open(&folder, cx);
    let cx = &mut open_page(&mut main);
    let Some(desktop) = Desktop::current() else {
        assert!(!shows("keymap_scheme-desktop", cx));
        return;
    };

    click("remove-execute", cx);
    click("keymap_scheme-desktop", cx);

    assert_eq!(saved(&folder).keymap_scheme, Scheme::Desktop);
    let expected = Keymap::for_desktop(desktop).with(Action::Execute, None);
    assert_eq!(cx.update(|_, cx| preferences::keymap(cx).clone()), expected);
}

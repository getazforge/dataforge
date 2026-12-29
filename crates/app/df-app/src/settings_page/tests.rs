use std::fs;

use df_core::{Settings, SettingsStore};
use gpui_kit::component::{ActiveTheme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext};

use super::{APPEARANCE, pages};
use crate::backend::Backend;
use crate::output::ConsoleOutput;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in};

const CHECKBOX: &str = "open_results_in_new_tab";

fn click(id: impl Into<ElementId>, cx: &mut VisualTestContext) {
    let id = id.into();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn shows(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn open(folder: &Folder, cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    (workspace, cx.clone())
}

/// The output of the active console.
fn output(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ConsoleOutput> {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console
            .expect("a console is active")
            .read(cx)
            .output()
            .clone()
    })
}

fn new_tabs(output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext) -> bool {
    output.read_with(cx, |output, _| output.results_in_new_tabs())
}

fn saved(folder: &Folder) -> Settings {
    SettingsStore::new(&folder.0)
        .load()
        .expect("the settings load")
}

#[gpui_kit::test]
fn a_ticked_box_is_saved_and_reaches_only_new_consoles(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-tick");
    let (workspace, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let first = output(&workspace, cx);

    click("open-settings", cx);
    assert!(shows("settings", cx));
    click(CHECKBOX, cx);

    assert!(saved(&folder).open_results_in_new_tab);
    assert!(!new_tabs(&first, cx));
    click("new-console", cx);
    let second = output(&workspace, cx);
    assert!(new_tabs(&second, cx));
    assert!(!new_tabs(&first, cx));

    click("open-settings", cx);
    click(CHECKBOX, cx);
    assert!(!saved(&folder).open_results_in_new_tab);
    assert!(new_tabs(&second, cx));
}

#[gpui_kit::test]
fn there_is_one_settings_tab_and_it_can_be_closed(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-one");
    let (workspace, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let tab = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.editors().read(cx).settings_tab().cloned()
        })
    };

    click("open-settings", cx);
    let opened = tab(cx).expect("the tab is open");
    click("new-console", cx);
    assert!(!shows("settings", cx));
    click("open-settings", cx);
    assert!(shows("settings", cx));
    assert_eq!(tab(cx), Some(opened));

    click("close-settings", cx);
    assert!(!shows("settings", cx));
    assert_eq!(tab(cx), None);
}

#[gpui_kit::test]
fn a_setting_that_cannot_be_saved_stays_and_says_why(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-damaged");
    fs::create_dir_all(&folder.0).expect("the folder is made");
    let file = folder.0.join("settings.json");
    fs::write(&file, "{").expect("the file is written");
    let (workspace, mut cx) = open(&folder, cx);
    let cx = &mut cx;

    click("open-settings", cx);
    assert!(!shows("settings-error", cx));
    click(CHECKBOX, cx);

    assert!(shows("settings-error", cx));
    assert_eq!(fs::read_to_string(&file).expect("the file is read"), "{");
    click("new-console", cx);
    let console = output(&workspace, cx);
    assert!(!new_tabs(&console, cx));
}

#[gpui_kit::test]
fn the_chosen_theme_shows_at_once_and_is_kept(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-theme");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let mode = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().mode);
    assert_eq!(mode(cx), ThemeMode::Dark);

    click("open-settings", cx);
    click(("settings-page", 1usize), cx);
    click("theme-light", cx);

    assert_eq!(mode(cx), ThemeMode::Light);
    let kept = fs::read_to_string(folder.0.join("theme")).expect("the choice is saved");
    assert_eq!(kept, "light");
}

#[gpui_kit::test]
fn searching_leaves_the_pages_that_match_until_escape(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-search");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    click("open-settings", cx);
    assert!(shows(CHECKBOX, cx));

    click("settings-search", cx);
    cx.update(|window, cx| window.input("theme", cx));
    // The only page found is shown.
    assert!(shows("theme-light", cx));
    assert!(!shows(CHECKBOX, cx));

    cx.simulate_keystrokes("escape");
    click(("settings-page", 0usize), cx);
    assert!(shows(CHECKBOX, cx));
}

#[test]
fn pages_are_found_by_their_name_and_by_their_settings() {
    assert_eq!(pages(""), ["Query execution", APPEARANCE]);
    assert_eq!(pages("QUERY"), ["Query execution"]);
    assert_eq!(pages("new tabs"), ["Query execution"]);
    assert_eq!(pages("theme"), [APPEARANCE]);
    assert_eq!(pages("nothing"), [""; 0]);
}

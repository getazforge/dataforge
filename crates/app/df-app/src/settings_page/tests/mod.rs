mod csv;
mod passwords;

use std::fs;
use std::sync::Arc;

use df_core::connection::{AiAccess, PasswordStorage};
use df_core::settings::{ThemeChoice, settings};
use df_core::{Settings, SettingsStore};
use df_driver_api::Engine;
use forge_secrets::MemoryStore;
use gpui_kit::component::{ActiveTheme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext};

use super::shortcuts::shortcuts;
use super::{found_on, pages};
use crate::backend::tests::profile;
use crate::backend::{Backend, profile_store};
use crate::output::ConsoleOutput;
use crate::windows::tests::window_called;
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

/// Opens the settings window.
fn open_settings(main: &mut VisualTestContext) -> VisualTestContext {
    click("open-settings", main);
    let mut settings = window_called("Settings", main).expect("the window is open");
    // Focus listeners only run in the active window.
    settings.update(|window, _| window.activate_window());
    settings.run_until_parked();
    settings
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

/// Shows the page of the list called `name`.
fn show_page(name: &str, cx: &mut VisualTestContext) {
    let position = pages("").iter().position(|page| *page == name);
    click(("settings-page", position.expect("a page")), cx);
}

/// Replaces what the field holds.
fn type_into(id: &'static str, text: &str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.simulate_keystrokes("secondary-a backspace");
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

fn saved(folder: &Folder) -> Settings {
    SettingsStore::new(&folder.0)
        .load()
        .expect("the settings load")
}

#[gpui_kit::test]
fn a_ticked_box_is_saved_and_reaches_only_new_consoles(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-tick");
    let (workspace, mut main) = open(&folder, cx);
    let main = &mut main;
    let first = output(&workspace, main);

    let cx = &mut open_settings(main);
    assert!(shows("settings", cx));
    show_page("Query execution", cx);
    click(CHECKBOX, cx);

    assert!(saved(&folder).open_results_in_new_tab);
    assert!(!new_tabs(&first, main));
    click("new-console", main);
    let second = output(&workspace, main);
    assert!(new_tabs(&second, main));
    assert!(!new_tabs(&first, main));

    click(CHECKBOX, cx);
    assert!(!saved(&folder).open_results_in_new_tab);
    assert!(new_tabs(&second, main));
}

#[gpui_kit::test]
fn there_is_one_settings_window_and_escape_closes_it(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-one");
    let (workspace, mut main) = open(&folder, cx);
    let main = &mut main;
    let panel = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.windows().read(cx).settings().cloned()
        })
    };
    let active = |cx: &mut VisualTestContext| cx.update(|window, _| window.is_window_active());

    let mut settings = open_settings(main);
    let opened = panel(main).expect("the window is open");
    main.update(|window, _| window.activate_window());
    main.run_until_parked();
    assert!(!active(&mut settings));

    // Opening it again brings it to the front.
    click("open-settings", main);
    assert!(active(&mut settings));
    assert_eq!(panel(main), Some(opened));
    assert_eq!(main.windows().len(), 2);

    settings.simulate_keystrokes("escape");
    assert!(window_called("Settings", main).is_none());
    assert_eq!(panel(main), None);
}

#[gpui_kit::test]
fn a_setting_that_cannot_be_saved_stays_and_says_why(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-damaged");
    fs::create_dir_all(&folder.0).expect("the folder is made");
    let file = folder.0.join("settings.json");
    fs::write(&file, "{").expect("the file is written");
    let (workspace, mut main) = open(&folder, cx);
    let main = &mut main;

    let cx = &mut open_settings(main);
    assert!(!shows("settings-error", cx));
    show_page("Query execution", cx);
    click(CHECKBOX, cx);

    assert!(shows("settings-error", cx));
    assert_eq!(fs::read_to_string(&file).expect("the file is read"), "{");
    click("new-console", main);
    let console = output(&workspace, main);
    assert!(!new_tabs(&console, main));
}

#[gpui_kit::test]
fn the_chosen_theme_shows_at_once_and_is_kept(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-theme");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let mode = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().mode);
    let cx = &mut open_settings(cx);
    show_page("Appearance", cx);

    for (id, chosen, shown) in [
        ("theme-dark", ThemeChoice::Dark, ThemeMode::Dark),
        ("theme-light", ThemeChoice::Light, ThemeMode::Light),
    ] {
        click(id, cx);
        assert_eq!(mode(cx), shown);
        assert_eq!(saved(&folder).theme, chosen);
    }
}

#[gpui_kit::test]
fn a_number_is_saved_as_typed_refused_out_of_range_and_reset(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-number");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);
    show_page("Data grid", cx);
    assert!(!shows("reset-page_size", cx));

    type_into("page_size", "500", cx);
    assert_eq!(saved(&folder).page_size, 500);
    assert!(!shows("settings-error", cx));

    for refused in ["0", "", "many"] {
        type_into("page_size", refused, cx);
        assert!(shows("settings-error", cx), "{refused}");
        assert_eq!(saved(&folder).page_size, 500);
    }

    click("reset-page_size", cx);
    assert_eq!(saved(&folder), Settings::default());
    assert!(!shows("settings-error", cx));
    assert!(!shows("reset-page_size", cx));
}

#[gpui_kit::test]
fn the_preview_follows_each_code_style_setting(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-style");
    let (workspace, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);
    show_page("Code style", cx);
    assert!(shows("code-preview", cx));
    let preview = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let settings = workspace.windows().read(cx).settings();
            let settings = settings.expect("the window is open");
            settings.read(cx).preview.text(cx)
        })
    };
    let first = preview(cx);
    assert!(first.starts_with("select c.id, c.name"), "{first}");

    let mut before = first.clone();
    for setting in [
        "keyword_case-upper",
        "column_breaks-after_comma",
        "break_conditions",
        "indent_subqueries",
    ] {
        click(setting, cx);
        let after = preview(cx);
        assert_ne!(after, before, "{setting}");
        before = after;
    }
    assert!(before.starts_with("SELECT"), "{before}");
    type_into("indent_size", "2", cx);
    assert_ne!(preview(cx), before);
    assert_eq!(saved(&folder).indent_size, 2);
}

#[gpui_kit::test]
fn searching_leaves_the_settings_that_match_until_escape(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-search");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);

    click("settings-search", cx);
    cx.update(|window, cx| window.input("null", cx));
    // The only page found is shown, with that setting alone.
    assert!(shows("null_text", cx));
    assert!(!shows("page_size", cx));

    cx.simulate_keystrokes("escape");
    assert!(shows("page_size", cx));
}

#[test]
fn every_setting_is_found_by_its_label_and_by_its_page() {
    for setting in settings() {
        for query in [setting.label.to_uppercase(), setting.page.to_lowercase()] {
            assert!(pages(&query).contains(&setting.page), "{query}");
            let mut found = found_on(setting.page, &query);
            assert!(found.any(|found| found == setting), "{query}");
        }
    }
    assert_eq!(pages("font"), ["Appearance", "Editor", "Data grid"]);
    assert_eq!(pages("nothing"), [""; 0]);
}

#[gpui_kit::test]
fn the_ai_access_page_lists_each_data_source_and_its_access(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-ai-access");
    let store = profile_store(&folder.0, Arc::new(MemoryStore::default()));
    let mut source = profile("shop", Engine::Postgres, 1, PasswordStorage::Never);
    source.ai_access = AiAccess::ReadOnly;
    store.save(&source, None).expect("the source is saved");
    let (_workspace, mut cx) = open(&folder, cx);
    let cx = &mut cx;

    let cx = &mut open_settings(cx);
    show_page("AI access", cx);

    cx.update(|window, cx| {
        window.render_frame(cx);
        let access = window.find(("ai-source-access", 0_usize));
        assert_eq!(access.label(), Some("Read only"));
    });
    assert!(shows("ai-copy-configuration", cx));
}

#[test]
fn shortcuts_are_found_by_name_and_by_key() {
    let [(_, general), (_, grid)] = shortcuts("");
    assert_eq!(
        general.len() + grid.len(),
        df_core::keymap::Action::ALL.len()
    );
    let names = |query: &str| shortcuts(query).map(|(_, found)| found);
    let [general, grid] = names("reformat");
    assert_eq!(general.len(), 1);
    assert_eq!((general[0].0, grid.len()), ("Reformat code", 0));
    // Alt is the same key everywhere.
    let [general, grid] = names("alt+insert");
    assert_eq!((general[0].0, grid[0].0), ("New", "Add row"));
    assert!(names("no such thing").iter().all(Vec::is_empty));
}

#[gpui_kit::test]
fn the_shortcuts_page_has_its_own_search(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-shortcuts");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);
    show_page("Shortcuts", cx);
    assert!(shows("Execute", cx));

    click("shortcuts-search", cx);
    cx.update(|window, cx| window.input("reformat", cx));
    assert!(shows("Reformat code", cx));
    assert!(!shows("Execute", cx));
    cx.simulate_keystrokes("escape");
    assert!(shows("Execute", cx));
}

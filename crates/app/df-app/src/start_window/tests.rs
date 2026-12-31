use std::fs;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use df_core::commands::commands;
use df_core::connection::PasswordStorage;
use df_core::keymap::Action;
use df_core::workspace::{
    Caret, HistoryEntry, HistoryOutcome, QueryHistory, SavedDock, SavedLayout, SavedTab,
    WorkspaceStore,
};
use df_driver_api::Engine;
use forge_secrets::MemoryStore;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::engine_of;
use crate::backend::tests::profile;
use crate::backend::{Backend, Command, Sources, profile_store};
use crate::data_sources::tests::{sources_window, type_text};
use crate::main_menu::tests::open_menu;
use crate::palette::tests::{chord, keys};
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::workspace::tests::{Folder, click, open, open_in, shown, write};

const DAMAGED: &str = "{\"tabs\": [";

fn tab(text: &str) -> SavedTab {
    SavedTab {
        data_source: "fixture".to_owned(),
        text: text.to_owned(),
        caret: Caret { line: 1, column: 3 },
    }
}

/// A folder where the default project has these tabs.
fn saved(test: &str, tabs: &[SavedTab]) -> Folder {
    let folder = Folder::new(test);
    WorkspaceStore::new(&folder.0)
        .save(DEFAULT_PROJECT, tabs)
        .unwrap();
    folder
}

fn close_from_the_palette(cx: &mut VisualTestContext) {
    keys(&chord(Action::FindAction), cx);
    cx.simulate_input("close project");
    keys("enter", cx);
}

/// What the start window lists, unless it is not on screen.
fn listed(cx: &mut VisualTestContext) -> Option<Vec<String>> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("start-window")?;
        let rows = (0..).map_while(|position: usize| window.try_find(("project", position)));
        Some(
            rows.map(|row| row.label().expect("a row has a label").to_owned())
                .collect(),
        )
    })
}

fn error_shown(cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("start-error")?.label().map(str::to_owned)
    })
}

fn choose(position: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("project", position), cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn closing_saves_the_project_and_lists_it(cx: &mut TestAppContext) {
    let folder = saved("start-close", &[tab("select 1")]);
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);
    write(&workspace, "select 'changed'", cx);
    drop(workspace);

    close_from_the_palette(cx);

    let rows = listed(cx).expect("the start window shows");
    let [row] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    // `default, 2026-01-31 09:05`
    let (name, saved_at) = row.split_once(", ").expect("a name and a time");
    assert_eq!(name, DEFAULT_PROJECT);
    assert_eq!(saved_at.len(), "2026-01-31 09:05".len(), "{saved_at}");
    let tabs = WorkspaceStore::new(&folder.0)
        .load(DEFAULT_PROJECT)
        .unwrap();
    assert_eq!(tabs[0].text, "select 'changed'");
    // The sessions end with it: the next console takes the same number.
    let ended = std::iter::from_fn(|| commands.try_recv().ok())
        .any(|command| matches!(command, Command::EndSessions));
    assert!(ended);
}

#[gpui_kit::test]
fn choosing_a_project_brings_it_back_and_saves_to_it(cx: &mut TestAppContext) {
    const OTHER: &str = "reports / año";
    let folder = saved("start-reopen", &[tab("select 'default'")]);
    let store = WorkspaceStore::new(&folder.0);
    let tabs = [tab("select 1"), tab("select 2")];
    let mut history = QueryHistory::default();
    history.push(HistoryEntry {
        sql: "select 1".to_owned(),
        started_at: SystemTime::UNIX_EPOCH,
        duration: Duration::from_millis(5),
        data_source: "fixture".to_owned(),
        outcome: HistoryOutcome::Failed,
    });
    let closed = |size| SavedDock { size, open: false };
    let docks = SavedLayout {
        left: closed(250.),
        bottom: closed(220.),
        right: Some(closed(280.)),
    };
    store.save(OTHER, &tabs).unwrap();
    store.save_history(OTHER, &history).unwrap();
    store.save_docks(OTHER, docks).unwrap();
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    close_from_the_palette(cx);
    // Closing saved the default project last, so it is listed first.
    let names = |rows: Vec<String>| -> Vec<String> {
        let name = |row: &String| row.split(", ").next().unwrap_or_default().to_owned();
        rows.iter().map(name).collect()
    };
    assert_eq!(listed(cx).map(names).unwrap(), [DEFAULT_PROJECT, OTHER]);

    choose(1, cx);
    assert_eq!(listed(cx), None);
    assert_eq!(shown(cx), [false, true, false]);
    close_from_the_palette(cx);

    assert_eq!(listed(cx).map(names).unwrap(), [OTHER, DEFAULT_PROJECT]);
    // What was saved on the way out is what was brought back.
    assert_eq!(store.load(OTHER).unwrap(), tabs);
    assert_eq!(store.load_history(OTHER).unwrap(), history);
    assert_eq!(store.load_docks(OTHER).unwrap(), Some(docks));
    assert_eq!(
        store.load(DEFAULT_PROJECT).unwrap(),
        [tab("select 'default'")]
    );
}

#[gpui_kit::test]
fn closing_the_start_window_saves_nothing(cx: &mut TestAppContext) {
    let folder = saved("start-quit", &[tab("select 1")]);
    let store = WorkspaceStore::new(&folder.0);
    let (_, visual) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    close_from_the_palette(visual);
    let later = [tab("select 'written since'")];
    store.save(DEFAULT_PROJECT, &later).unwrap();

    assert!(visual.simulate_close(), "the window closes");
    cx.quit();

    assert_eq!(store.load(DEFAULT_PROJECT).unwrap(), later);
}

#[gpui_kit::test]
fn a_damaged_project_stays_on_the_start_window_with_the_error(cx: &mut TestAppContext) {
    let folder = saved("start-damaged", &[tab("select 1")]);
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    close_from_the_palette(cx);
    assert_eq!(error_shown(cx), None);
    let path = folder.0.join("projects").join("default.json");
    fs::write(&path, DAMAGED).unwrap();

    choose(0, cx);

    assert_eq!(listed(cx).map(|rows| rows.len()), Some(1));
    let error = error_shown(cx).expect("the error shows");
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(error.ends_with("will not be saved."), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), DAMAGED);
}

#[gpui_kit::test]
fn close_project_is_disabled_without_a_configuration_folder(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    assert!(
        commands()
            .iter()
            .any(|command| command.id() == "close_project")
    );

    close_from_the_palette(cx);

    assert_eq!(listed(cx), None);
    keys("escape", cx);
    open_menu("File", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let items = window.find_all_by_role(gpui_kit::Role::MenuItem);
        let item = items
            .iter()
            .find(|item| item.label() == Some("Close project"))
            .expect("it is in the menu");
        assert_eq!(item.disabled(), Some(true));
    });
}

#[gpui_kit::test]
fn the_file_menu_closes_the_project(cx: &mut TestAppContext) {
    let folder = saved("start-menu", &[tab("select 1")]);
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);

    open_menu("File", cx);
    cx.update(|window, cx| window.render_frame(cx));
    click("close_project", cx);

    assert_eq!(listed(cx).map(|rows| rows.len()), Some(1));
}

#[gpui_kit::test]
fn unsaved_data_sources_are_asked_about_first(cx: &mut TestAppContext) {
    let folder = saved("start-unsaved", &[tab("select 1")]);
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    click("open-data-sources", cx);
    let sources = sources_window(cx);
    click("source-add", sources);
    type_text("postg", sources);
    keys("enter", sources);

    close_from_the_palette(cx);
    assert_eq!(listed(cx), None);
    click("close-sources-discard", sources);

    assert_eq!(listed(cx).map(|rows| rows.len()), Some(1));
}

#[test]
fn a_projects_engine_is_that_of_its_first_tabs_data_source() {
    let folder = saved("start-engine", &[tab("select 1")]);
    let store = WorkspaceStore::new(&folder.0);
    let profiles = || profile_store(&folder.0, Arc::new(MemoryStore::default()));
    let engine = || {
        let sources = Sources::unserved(Some(profiles()));
        engine_of(DEFAULT_PROJECT, &store, &sources)
    };
    assert_eq!(engine(), None);

    let save = |name, engine| {
        let source = profile(name, engine, 1, PasswordStorage::Never);
        profiles().save(&source, None).unwrap();
    };
    save("another", Engine::Postgres);
    assert_eq!(engine(), None);
    save("fixture", Engine::MySql);
    assert_eq!(engine(), Some(Engine::MySql));

    store.save(DEFAULT_PROJECT, &[]).unwrap();
    assert_eq!(engine(), None);
}

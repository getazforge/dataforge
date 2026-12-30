mod docks;
mod keeper;

use std::fs;
use std::path::{Path, PathBuf};

use df_core::workspace::{Caret, SavedTab, WorkspaceStore};
use gpui_kit::component::input::Position;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::DEFAULT_PROJECT as PROJECT;
use crate::backend::{Backend, Command};
use crate::output::log::Outcome;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, click, open, open_in};

/// The name of the fake backend's data source.
const SOURCE: &str = "fixture";
const DAMAGED: &str = "{\"tabs\": [";

impl Folder {
    fn store(&self) -> WorkspaceStore {
        WorkspaceStore::new(&self.0)
    }

    /// Where the project's tabs are saved, with the directory it is in made.
    fn file(&self) -> PathBuf {
        let projects = self.0.join("projects");
        fs::create_dir_all(&projects).unwrap();
        projects.join(format!("{PROJECT}.json"))
    }

    fn open<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        open_in(Backend::disconnected(), Some(self.0.clone()), cx)
    }
}

fn tab(data_source: &str, text: &str, line: usize, column: usize) -> SavedTab {
    SavedTab {
        data_source: data_source.to_owned(),
        text: text.to_owned(),
        caret: Caret { line, column },
    }
}

fn open_tabs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<SavedTab> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).saved_tabs(cx)
    })
}

/// The name and caret of the console on screen.
fn active(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, String) {
    cx.run_until_parked();
    let status_line = workspace.read_with(cx, |workspace, _| workspace.status_line().clone());
    status_line.read_with(cx, |line, cx| {
        let console = line.console(cx).expect("a console is open");
        (console.to_string(), line.caret(cx).expect("it has a caret"))
    })
}

fn close_window(cx: &mut VisualTestContext) {
    assert!(cx.simulate_close(), "the window closes");
}

#[gpui_kit::test]
fn saved_tabs_come_back_in_order_and_open_no_session(cx: &mut TestAppContext) {
    let folder = Folder::new("restore");
    let tabs = [
        tab("dfaudit-pg-a", "select 1;\nselect 2;\n", 2, 5),
        tab("elsewhere", "-- año 漢字 🦀\n\tselect 3", 1, 12),
        tab("dfaudit-pg-a", "", 1, 1),
    ];
    folder.store().save(PROJECT, &tabs).unwrap();
    let (backend, mut commands) = Backend::fake();

    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);

    assert_eq!(open_tabs(&workspace, cx), tabs);
    assert_eq!(
        active(&workspace, cx),
        ("Console 1".to_owned(), "2:5".to_owned())
    );
    // No tab is on the only source there is, so nothing connects.
    assert!(commands.try_recv().is_err());

    // A source the app does not know keeps its name through the next save.
    close_window(cx);
    assert_eq!(folder.store().load(PROJECT).unwrap(), tabs);
}

#[gpui_kit::test]
fn closing_the_window_saves_the_open_tabs_in_order(cx: &mut TestAppContext) {
    let folder = Folder::new("close");
    let (workspace, cx) = folder.open(cx);
    click("new-console", cx);
    cx.run_until_parked();
    let editor = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).editor().clone()
    });
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_value("select 'second';\n-- ñ", window, cx);
            editor.set_cursor_position(Position::new(1, 3), window, cx);
        });
    });
    // The first tab stays in its group, and the second moves to one on its right.
    click("split-right", cx);
    cx.run_until_parked();

    close_window(cx);

    assert_eq!(
        folder.store().load(PROJECT).unwrap(),
        [
            tab(SOURCE, "", 1, 1),
            tab(SOURCE, "select 'second';\n-- ñ", 2, 4),
        ]
    );
}

#[gpui_kit::test]
fn quitting_saves_the_open_tabs(cx: &mut TestAppContext) {
    let folder = Folder::new("quit");
    let (workspace, visual) = folder.open(cx);
    let open = open_tabs(&workspace, visual);

    cx.quit();

    assert_eq!(folder.store().load(PROJECT).unwrap(), open);
}

#[gpui_kit::test]
fn a_saved_list_without_tabs_opens_one_empty_console(cx: &mut TestAppContext) {
    let folder = Folder::new("empty");
    folder.store().save(PROJECT, &[]).unwrap();

    let (workspace, cx) = folder.open(cx);

    assert_eq!(open_tabs(&workspace, cx), [tab(SOURCE, "", 1, 1)]);
}

/// The errors among the messages of the console on screen.
fn failures(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx).console().expect("a console");
        let entries = output.read(cx).log().entries();
        entries
            .iter()
            .filter_map(|entry| match &entry.outcome {
                Outcome::Failed(error) => Some(error.clone()),
                _ => None,
            })
            .collect()
    })
}

/// Opens on a file that cannot be loaded, and checks what is shown and logged.
fn assert_opens_the_default_console_and_names(
    path: &Path,
    folder: &Folder,
    cx: &mut TestAppContext,
) {
    let (workspace, cx) = folder.open(cx);

    assert_eq!(open_tabs(&workspace, cx), [tab(SOURCE, "", 1, 1)]);
    let logged = failures(&workspace, cx);
    let [error] = logged.as_slice() else {
        panic!("{logged:?}");
    };
    assert!(error.contains(&path.display().to_string()), "{error}");

    close_window(cx);
}

#[gpui_kit::test]
fn a_file_that_does_not_parse_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    let folder = Folder::new("damaged");
    let path = folder.file();
    fs::write(&path, DAMAGED).unwrap();

    assert_opens_the_default_console_and_names(&path, &folder, cx);

    assert_eq!(fs::read_to_string(&path).unwrap(), DAMAGED);
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    let folder = Folder::new("unreadable");
    // A directory in the file's place fails to read, whoever runs the test.
    let path = folder.file();
    fs::create_dir(&path).unwrap();

    assert_opens_the_default_console_and_names(&path, &folder, cx);

    assert!(path.is_dir());
}

#[gpui_kit::test]
fn a_damaged_layout_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    const WIDE: &str = r#"{"tabs": [], "docks": {"left": "wide"}}"#;
    let folder = Folder::new("damaged-docks");
    let path = folder.file();
    fs::write(&path, WIDE).unwrap();

    assert_opens_the_default_console_and_names(&path, &folder, cx);

    assert_eq!(fs::read_to_string(&path).unwrap(), WIDE);
}

#[gpui_kit::test]
fn a_damaged_history_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    const NUMBER: &str = r#"{"tabs": [], "history": 5}"#;
    let folder = Folder::new("damaged-history");
    let path = folder.file();
    fs::write(&path, NUMBER).unwrap();

    assert_opens_the_default_console_and_names(&path, &folder, cx);

    assert_eq!(fs::read_to_string(&path).unwrap(), NUMBER);
}

#[gpui_kit::test]
fn a_file_damaged_while_the_app_runs_is_not_saved_over(cx: &mut TestAppContext) {
    let folder = Folder::new("damaged-later");
    let (_, cx) = folder.open(cx);
    let path = folder.file();
    fs::write(&path, DAMAGED).unwrap();

    close_window(cx);

    assert_eq!(fs::read_to_string(&path).unwrap(), DAMAGED);
}

#[gpui_kit::test]
fn without_a_config_folder_nothing_is_saved_on_the_way_out(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);

    // Saving is what would hook the window's close.
    assert!(
        !cx.simulate_close(),
        "nothing waits for the window to close"
    );
}

#[gpui_kit::test]
fn a_tab_saved_without_a_data_source_takes_the_active_one(cx: &mut TestAppContext) {
    let folder = Folder::new("unbound");
    folder
        .store()
        .save(PROJECT, &[tab("", "select 1", 1, 1)])
        .unwrap();

    let (workspace, cx) = folder.open(cx);

    assert_eq!(open_tabs(&workspace, cx), [tab(SOURCE, "select 1", 1, 1)]);
}

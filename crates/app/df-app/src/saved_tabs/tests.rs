use std::fs;
use std::path::PathBuf;

use df_core::workspace::{Caret, SavedTab, WorkspaceStore};
use gpui_kit::component::input::Position;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::PROJECT;
use crate::backend::{Backend, BrowseCommand, Command};
use crate::dev_source;
use crate::output::log::Outcome;
use crate::workspace::Workspace;
use crate::workspace::tests::{click, open_in};

/// A configuration folder that removes itself.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let directory = std::env::temp_dir().join(format!("df-app-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self(directory)
    }

    fn store(&self) -> WorkspaceStore {
        WorkspaceStore::new(&self.0)
    }

    fn open<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Workspace>, &'a mut VisualTestContext) {
        open_in(Backend::disconnected(), Some(self.0.clone()), cx)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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
        tab("elsewhere", "-- año 漢字 🦀\n\tselect 3", 1, 9),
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
    // Only the explorer asks for something: it lists the schemas on every start.
    let asked: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(matches!(
        asked.as_slice(),
        [Command::Browse(BrowseCommand::Schemas(_))]
    ));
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

    let source = dev_source::profile().config.name;
    assert_eq!(
        folder.store().load(PROJECT).unwrap(),
        [
            tab(&source, dev_source::SCRIPT, 1, 1),
            tab(&source, "select 'second';\n-- ñ", 2, 4),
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

    let source = dev_source::profile().config.name;
    assert_eq!(open_tabs(&workspace, cx), [tab(&source, "", 1, 1)]);
}

#[gpui_kit::test]
fn a_damaged_file_is_reported_and_left_as_it_is(cx: &mut TestAppContext) {
    let folder = Folder::new("damaged");
    let path = folder.0.join(format!("projects/{PROJECT}.json"));
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(&path, "{\"tabs\": [").unwrap();

    let (workspace, cx) = folder.open(cx);

    let source = dev_source::profile().config.name;
    assert_eq!(
        open_tabs(&workspace, cx),
        [tab(&source, dev_source::SCRIPT, 1, 1)]
    );
    let logged: Vec<_> = workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx).console().expect("a console");
        let entries = output.read(cx).log().entries();
        entries.iter().map(|entry| entry.outcome.clone()).collect()
    });
    let [Outcome::Failed(error)] = logged.as_slice() else {
        panic!("{logged:?}");
    };
    assert!(error.contains(&path.display().to_string()), "{error}");

    close_window(cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"tabs\": [");
}

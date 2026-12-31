mod attached;

use std::fs;
use std::path::PathBuf;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, Role, SharedString, TestAppContext, VisualTestContext};

use crate::backend::Backend;
use crate::editor_area::files_tests::{close_tab, tabs};
use crate::explorer::tests::{click, dialog_open, label, press};
use crate::main_menu::tests::open_menu as open_main_menu;
use crate::palette::tests::{command_enabled, keys, run_command};
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open, open_in, write};

/// The fake backend's data source.
const SOURCE: &str = "fixture";

impl Folder {
    /// Where the project's query files of `source` are.
    fn queries(&self, source: &str) -> PathBuf {
        self.0.join("queries").join(DEFAULT_PROJECT).join(source)
    }

    /// Puts a file there as another program would.
    pub(crate) fn query(&self, source: &str, name: &str, text: &str) -> PathBuf {
        let folder = self.queries(source);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), text).unwrap();
        folder.join(name)
    }
}

fn open_with_files<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    press("stripe-files", cx);
    (workspace, cx)
}

pub(crate) fn file(source: &str, name: &str) -> SharedString {
    format!("file/{source}/{name}").into()
}

/// The rows of the files, the selected one starred. `None` while the dock is closed.
fn rows(cx: &mut VisualTestContext) -> Option<Vec<String>> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("files")?;
        let rows = window.within("files").find_all_by_role(Role::TreeItem);
        let row = |row: &gpui_kit::test::ElementSnapshot| {
            let mark = if row.selected() == Some(true) {
                "*"
            } else {
                ""
            };
            format!("{}{mark}", row.label().unwrap_or_default())
        };
        Some(rows.iter().map(row).collect())
    })
}

pub(crate) fn double_click(id: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.double_click(id, cx);
    });
    cx.run_until_parked();
}

/// Right-clicks the file and chooses from its menu.
fn choose(id: SharedString, item: &'static str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
    press(item, cx);
}

/// Whether the keyboard is in the active console.
fn console_focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    let console = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").clone()
    });
    cx.update(|window, cx| console.focus_handle(cx).is_focused(window))
}

#[gpui_kit::test]
fn the_dock_is_closed_at_first_and_says_when_there_is_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new("files-empty");
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    assert_eq!(rows(cx), None);

    press("stripe-files", cx);
    assert_eq!(rows(cx), Some(Vec::new()));
    assert_eq!(label("files-empty", cx).as_deref(), Some("No query files"));

    press("stripe-files", cx);
    assert_eq!(rows(cx), None);
    run_command("Files", cx);
    assert_eq!(rows(cx), Some(Vec::new()));
}

#[gpui_kit::test]
fn the_files_are_listed_by_data_source_when_the_dock_opens_or_refreshes(cx: &mut TestAppContext) {
    let folder = Folder::new("files-list");
    folder.query(SOURCE, "b.sql", "");
    folder.query(SOURCE, "a.sql", "");
    folder.query("%50%47%20a", "c.sql", "");
    folder.query("", "loose.sql", "");
    let (_, cx) = open_with_files(&folder, cx);
    let listed = ["fixture", "a.sql", "b.sql", "PG a", "c.sql", "loose.sql"];
    assert_eq!(rows(cx).unwrap(), listed);
    assert_eq!(label("files-empty", cx), None);

    fs::remove_dir_all(folder.queries(SOURCE)).unwrap();
    // Nothing reads the disk for a new frame.
    assert_eq!(rows(cx).unwrap(), listed);
    press("files-refresh", cx);
    assert_eq!(rows(cx).unwrap(), ["PG a", "c.sql", "loose.sql"]);

    press("stripe-files", cx);
    folder.query("", "later.sql", "");
    press("stripe-files", cx);
    assert_eq!(
        rows(cx).unwrap(),
        ["PG a", "c.sql", "later.sql", "loose.sql"]
    );
}

#[gpui_kit::test]
fn a_double_click_or_enter_opens_a_file_once(cx: &mut TestAppContext) {
    let folder = Folder::new("files-open");
    folder.query(SOURCE, "a.sql", "select 'a'");
    folder.query(SOURCE, "b.sql", "select 'b'");
    let (workspace, cx) = open_with_files(&folder, cx);

    click(file(SOURCE, "a.sql"), cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1"]);
    double_click(file(SOURCE, "a.sql"), cx);
    assert_eq!(
        tabs(&workspace, cx),
        (
            vec!["Console 1".into(), "a.sql".into()],
            "select 'a'".into()
        )
    );
    assert!(console_focused(&workspace, cx));

    click(file(SOURCE, "b.sql"), cx);
    keys("enter", cx);
    assert_eq!(tabs(&workspace, cx).1, "select 'b'");
    assert!(console_focused(&workspace, cx));

    choose(file(SOURCE, "a.sql"), "file-open", cx);
    let (names, text) = tabs(&workspace, cx);
    assert_eq!(names, ["Console 1", "a.sql", "b.sql"]);
    assert_eq!(text, "select 'a'");
    assert!(console_focused(&workspace, cx));
}

#[gpui_kit::test]
fn an_unedited_tab_takes_what_the_file_holds_when_it_is_opened_again(cx: &mut TestAppContext) {
    let folder = Folder::new("files-open-again");
    folder.query(SOURCE, "a.sql", "one");
    let (workspace, cx) = open_with_files(&folder, cx);
    double_click(file(SOURCE, "a.sql"), cx);
    folder.query(SOURCE, "a.sql", "two");

    double_click(file(SOURCE, "a.sql"), cx);

    assert_eq!(tabs(&workspace, cx).1, "two");
}

#[gpui_kit::test]
fn renaming_a_file_renames_its_tab_and_refuses_a_taken_name(cx: &mut TestAppContext) {
    let folder = Folder::new("files-rename");
    let old = folder.query(SOURCE, "a.sql", "select 'a'");
    folder.query(SOURCE, "b.sql", "select 'b'");
    let (workspace, cx) = open_with_files(&folder, cx);
    double_click(file(SOURCE, "a.sql"), cx);
    // Not saved yet: the pause has not passed.
    write(&workspace, "select 'edited'", cx);

    click(file(SOURCE, "a.sql"), cx);
    keys("f2", cx);
    assert!(dialog_open(cx));
    cx.simulate_input("b");
    press("layout-submit", cx);
    assert!(dialog_open(cx));
    let error = label("layout-error", cx);
    assert_eq!(
        error.as_deref(),
        Some("there is already a file named `b.sql`")
    );

    keys("secondary-a", cx);
    cx.simulate_input("c");
    keys("enter", cx);
    assert!(!dialog_open(cx));
    assert_eq!(rows(cx).unwrap(), ["fixture", "b.sql", "c.sql"]);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1", "c.sql"]);

    close_tab(2, cx);
    assert!(!old.exists());
    let renamed = old.with_file_name("c.sql");
    assert_eq!(fs::read_to_string(renamed).unwrap(), "select 'edited'");
}

#[gpui_kit::test]
fn deleting_a_file_asks_and_leaves_its_tab_as_a_console(cx: &mut TestAppContext) {
    let folder = Folder::new("files-delete");
    let path = folder.query(SOURCE, "a.sql", "select 'a'");
    let (workspace, cx) = open_with_files(&folder, cx);
    double_click(file(SOURCE, "a.sql"), cx);

    click(file(SOURCE, "a.sql"), cx);
    keys("delete", cx);
    press("layout-cancel", cx);
    assert!(path.exists());

    choose(file(SOURCE, "a.sql"), "file-delete", cx);
    press("layout-submit", cx);
    assert!(!path.exists());
    assert!(!dialog_open(cx));
    assert_eq!(rows(cx), Some(Vec::new()));
    assert_eq!(
        tabs(&workspace, cx),
        (
            vec!["Console 1".into(), "Console 2".into()],
            "select 'a'".into()
        )
    );

    close_tab(2, cx);
    assert!(!path.exists(), "the console no longer saves to the file");
}

#[gpui_kit::test]
fn the_menu_copies_the_path(cx: &mut TestAppContext) {
    let folder = Folder::new("files-copy-path");
    let path = folder.query(SOURCE, "a.sql", "");
    let (_, cx) = open_with_files(&folder, cx);

    choose(file(SOURCE, "a.sql"), "file-copy-path", cx);

    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(path.display().to_string()));
}

#[gpui_kit::test]
fn the_folders_collapse_and_the_open_file_is_found_in_them(cx: &mut TestAppContext) {
    let folder = Folder::new("files-folders");
    folder.query("one", "a.sql", "");
    folder.query("two", "b.sql", "");
    let (_, cx) = open_with_files(&folder, cx);
    double_click(file("two", "b.sql"), cx);

    press("files-collapse", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "two"]);
    // A refresh leaves them closed.
    press("files-refresh", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "two"]);

    press("files-select-open", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "two", "b.sql*"]);

    press("files-expand", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "a.sql", "two", "b.sql*"]);

    // Enter closes and opens a folder.
    keys("up", cx);
    keys("enter", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "a.sql", "two*"]);
    keys("enter", cx);
    assert_eq!(rows(cx).unwrap(), ["one", "a.sql", "two*", "b.sql"]);
}

#[gpui_kit::test]
fn a_new_file_is_made_for_the_active_data_source_and_opened(cx: &mut TestAppContext) {
    let folder = Folder::new("files-new");
    let (workspace, cx) = open_with_files(&folder, cx);

    press("files-new", cx);
    assert_eq!(rows(cx).unwrap(), ["fixture", "query_1.sql"]);
    run_command("New query file", cx);
    open_main_menu("File", cx);
    press("new_query_file", cx);

    assert_eq!(
        rows(cx).unwrap(),
        ["fixture", "query_1.sql", "query_2.sql", "query_3.sql"]
    );
    assert_eq!(
        tabs(&workspace, cx).0,
        ["Console 1", "query_1.sql", "query_2.sql", "query_3.sql"]
    );
    assert!(console_focused(&workspace, cx));
    assert!(folder.queries(SOURCE).join("query_3.sql").is_file());
}

#[gpui_kit::test]
fn without_a_configuration_folder_there_are_no_files(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);

    for title in ["New query file", "Files"] {
        assert!(!command_enabled(title, cx), "{title}");
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("stripe-files").is_none());
    });
}

#[gpui_kit::test]
fn a_closed_project_lets_go_of_its_editors(cx: &mut TestAppContext) {
    let folder = Folder::new("files-closed-project");
    let (workspace, cx) = open_with_files(&folder, cx);
    press("files-new", cx);
    let editors = workspace.read_with(cx, |workspace, _| workspace.editors().downgrade());
    drop(workspace);

    run_command("Close project", cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();

    assert!(editors.upgrade().is_none());
}

#[gpui_kit::test]
fn a_dock_left_open_lists_the_files_when_the_project_opens_again(cx: &mut TestAppContext) {
    let folder = Folder::new("files-reopened");
    folder.query(SOURCE, "a.sql", "select 1;");
    let (_, window) = open_with_files(&folder, cx);
    let listed = Some(vec![SOURCE.to_owned(), "a.sql".to_owned()]);
    assert_eq!(rows(window), listed);
    assert!(window.simulate_close(), "the window closes");

    let (_, window) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    assert_eq!(rows(window), listed);
}

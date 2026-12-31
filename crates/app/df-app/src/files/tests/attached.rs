use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::{SharedString, TestAppContext, VisualTestContext};

use super::*;

/// A folder of scripts as a repository would have them.
fn scripts(folder: &Folder) -> PathBuf {
    let scripts = folder.0.join("repository").join("scripts");
    fs::create_dir_all(scripts.join("reports/old")).unwrap();
    fs::write(scripts.join("a.sql"), "select 'a'").unwrap();
    fs::write(scripts.join("readme.md"), "").unwrap();
    fs::write(scripts.join("reports/b.sql"), "select 'b'").unwrap();
    // As the dock names it.
    fs::canonicalize(scripts).unwrap()
}

/// Attaches `path` as the user does, with the system's dialog.
fn attach(path: PathBuf, cx: &mut VisualTestContext) {
    press("files-attach", cx);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
}

fn disk_folder(path: &Path) -> SharedString {
    format!("disk-folder:{}", path.display()).into()
}

fn disk_file(path: &Path) -> SharedString {
    format!("disk-file:{}", path.display()).into()
}

#[gpui_kit::test]
fn an_attached_folder_is_read_as_it_opens_and_listed_again_later(cx: &mut TestAppContext) {
    let folder = Folder::new("files-attached");
    folder.query(SOURCE, "mine.sql", "");
    let scripts = scripts(&folder);
    let (_, window) = open_with_files(&folder, cx);

    attach(scripts.clone(), window);
    let opened = ["fixture", "mine.sql", "scripts*", "reports", "a.sql"];
    assert_eq!(rows(window).unwrap(), opened);

    // What appears on disk is listed when asked for again.
    fs::write(scripts.join("c.sql"), "").unwrap();
    assert_eq!(rows(window).unwrap(), opened);
    press("files-refresh", window);
    assert_eq!(rows(window).unwrap().last().unwrap(), "c.sql");

    click(disk_folder(&scripts.join("reports")), window);
    assert_eq!(
        rows(window).unwrap(),
        [
            "fixture", "mine.sql", "scripts", "reports*", "old", "b.sql", "a.sql", "c.sql"
        ]
    );
    press("files-collapse", window);
    assert_eq!(rows(window).unwrap(), ["fixture", "scripts"]);

    // The project keeps the folder, closed until it is opened.
    assert!(window.simulate_close(), "the window closes");
    let (_, window) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    let listed = rows(window).unwrap();
    assert_eq!(listed.last().unwrap(), "scripts");
}

#[gpui_kit::test]
fn a_file_of_an_attached_folder_is_edited_in_place(cx: &mut TestAppContext) {
    let folder = Folder::new("files-attached-edit");
    let scripts = scripts(&folder);
    let script = scripts.join("a.sql");
    // Opening and closing it leaves even these as they are.
    let script_text = "\u{feff}select 'a';\r\nselect 2;\r\n";
    fs::write(&script, script_text).unwrap();
    let (workspace, cx) = open_with_files(&folder, cx);
    attach(scripts, cx);

    double_click(disk_file(&script), cx);
    assert_eq!(tabs(&workspace, cx).0, ["Console 1", "a.sql"]);
    close_tab(2, cx);
    assert_eq!(fs::read_to_string(&script).unwrap(), script_text);

    double_click(disk_file(&script), cx);
    write(&workspace, "select 'edited'", cx);
    close_tab(3, cx);
    assert_eq!(fs::read_to_string(&script).unwrap(), "select 'edited'");
}

#[gpui_kit::test]
fn detaching_a_folder_or_pressing_delete_leaves_the_disk_alone(cx: &mut TestAppContext) {
    let folder = Folder::new("files-detach");
    let scripts = scripts(&folder);
    let script = scripts.join("a.sql");
    let (_, cx) = open_with_files(&folder, cx);
    attach(scripts.clone(), cx);

    click(disk_file(&script), cx);
    keys("delete", cx);
    keys("f2", cx);
    assert!(!dialog_open(cx));

    choose(disk_folder(&scripts), "folder-detach", cx);

    assert_eq!(rows(cx), Some(Vec::new()));
    assert_eq!(label("files-empty", cx).as_deref(), Some("No query files"));
    assert_eq!(fs::read_to_string(script).unwrap(), "select 'a'");
}

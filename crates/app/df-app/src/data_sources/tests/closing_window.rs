//! Closing the window, which first asks about unsaved data source changes.

use std::fs;

use gpui_kit::{TestAppContext, VisualTestContext};

use super::{add, click, dialog_open, fill, listed, names_on_disk, on_disk, open, save, shows};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

fn window_closed(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.windows().is_empty()
}

/// Whether the open tabs have been written, which the window does as it closes.
fn tabs_saved(folder: &Folder) -> bool {
    folder.0.join("projects/default.json").exists()
}

/// Asks the window to close over unsaved changes, which it does not do yet.
fn ask_to_close(folder: &Folder, cx: &mut VisualTestContext) {
    assert!(!cx.simulate_close(), "the window waits for an answer");
    assert!(dialog_open(cx));
    assert!(!window_closed(cx));
    assert!(!tabs_saved(folder));
}

#[gpui_kit::test]
fn without_changes_the_window_closes_at_once(cx: &mut TestAppContext) {
    let folder = Folder::new("window-unchanged");
    save(&folder, &["a"]);
    let (_, cx) = open(&folder, cx);

    assert!(cx.simulate_close());

    assert!(!dialog_open(cx));
    assert!(tabs_saved(&folder));
}

#[gpui_kit::test]
fn cancel_keeps_the_window_and_the_changes(cx: &mut TestAppContext) {
    let folder = Folder::new("window-cancel");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);

    ask_to_close(&folder, cx);
    click("close-sources-cancel", cx);

    assert!(!dialog_open(cx));
    assert!(!window_closed(cx));
    assert!(!tabs_saved(&folder));
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(names_on_disk(&folder), [""; 0]);
}

#[gpui_kit::test]
fn discard_closes_the_window_and_writes_no_profile(cx: &mut TestAppContext) {
    let folder = Folder::new("window-discard");
    save(&folder, &["a"]);
    let before = on_disk(&folder);
    let (_, cx) = open(&folder, cx);
    fill(Field::Host, "elsewhere", cx);
    add("postg", cx);

    ask_to_close(&folder, cx);
    click("close-sources-discard", cx);

    assert!(window_closed(cx));
    assert!(tabs_saved(&folder));
    assert_eq!(on_disk(&folder), before);
}

#[gpui_kit::test]
fn apply_writes_the_changes_then_closes_the_window(cx: &mut TestAppContext) {
    let folder = Folder::new("window-apply");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);

    ask_to_close(&folder, cx);
    click("close-sources-apply", cx);

    assert!(window_closed(cx));
    assert!(tabs_saved(&folder));
    assert_eq!(names_on_disk(&folder), ["PostgreSQL"]);
}

#[gpui_kit::test]
fn an_apply_that_fails_keeps_the_window_open_on_the_tab(cx: &mut TestAppContext) {
    let folder = Folder::new("window-failed");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);
    // A file where the profiles folder goes cannot be written into, whoever runs this.
    fs::create_dir_all(&folder.0).expect("the config folder is made");
    fs::write(folder.0.join("profiles"), "").expect("the file is written");
    // Out of sight, so that the failure has to bring the tab back.
    click("new-console", cx);

    ask_to_close(&folder, cx);
    click("close-sources-apply", cx);

    assert!(!dialog_open(cx));
    assert!(!window_closed(cx));
    assert!(!tabs_saved(&folder));
    assert!(shows("source-error", cx));
}

#[gpui_kit::test]
fn changes_that_cannot_be_applied_leave_apply_disabled(cx: &mut TestAppContext) {
    let folder = Folder::new("window-name-error");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);
    fill(Field::Name, "", cx);

    ask_to_close(&folder, cx);
    click("close-sources-apply", cx);

    assert!(dialog_open(cx));
    assert!(!window_closed(cx));
    assert_eq!(names_on_disk(&folder), [""; 0]);
}

#[gpui_kit::test]
fn asking_again_leaves_one_dialog_that_closes_the_window(cx: &mut TestAppContext) {
    let folder = Folder::new("window-twice");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);

    // The tab's own question is replaced by the window's, asked twice.
    click("close-data-sources", cx);
    ask_to_close(&folder, cx);
    ask_to_close(&folder, cx);
    click("close-sources-cancel", cx);
    assert!(!dialog_open(cx));

    ask_to_close(&folder, cx);
    click("close-sources-discard", cx);
    assert!(window_closed(cx));
}

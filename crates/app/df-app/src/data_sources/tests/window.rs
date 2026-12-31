use super::{
    add, click, close, dialog_open, label, listed, main_window, names_on_disk, offered, on_disk,
    open, save, shows, sources_open, sources_window,
};
use crate::backend::Backend;
use crate::workspace::tests::{Folder, open_in};
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn a_failed_apply_says_why_and_keeps_what_was_not_written(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-failed");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);
    // Saved by someone else since the window opened.
    save(&folder, &["PostgreSQL"]);

    click("source-apply", cx);

    assert_eq!(
        label("source-error", cx).as_deref(),
        Some("there is already a connection called `PostgreSQL`")
    );
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(on_disk(&folder)[0].host, "db");

    // Nor does closing the window, which stays to show why.
    close(cx);
    click("close-sources-apply", cx);
    assert!(!dialog_open(cx));
    assert!(shows("source-error", cx));
}

#[gpui_kit::test]
fn closing_with_unsaved_changes_asks(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-closing");
    let (_, cx) = open(&folder, cx);
    let main = main_window(cx);
    add("postg", cx);

    // The system's close button asks as Escape does.
    assert!(!cx.simulate_close());
    assert!(dialog_open(cx));
    click("close-sources-cancel", cx);
    assert!(!dialog_open(cx));
    assert_eq!(listed(cx), ["PostgreSQL"]);

    close(cx);
    click("close-sources-discard", cx);
    assert!(!sources_open(main));
    assert_eq!(names_on_disk(&folder), [""; 0]);

    click("open-data-sources", main);
    let cx = sources_window(main);
    assert_eq!(listed(cx), [""; 0]);
    add("postg", cx);
    close(cx);
    click("close-sources-apply", cx);
    assert!(!sources_open(main));
    assert_eq!(names_on_disk(&folder), ["PostgreSQL"]);

    // With nothing unsaved it just closes.
    click("open-data-sources", main);
    close(sources_window(main));
    assert!(!sources_open(main));
}

#[gpui_kit::test]
fn the_window_opens_once_and_leaves_the_consoles_alone(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-once");
    let (workspace, cx) = open(&folder, cx);
    let main = main_window(cx);
    let active = workspace.read_with(main, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        assert_eq!(editors.saved_tabs(cx).len(), 1);
        editors.active_console().is_some()
    });
    assert!(active && shows("run", main));

    // Opening it again shows the one that is open, edits and all.
    add("postg", cx);
    main.update(|window, _| window.activate_window());
    click("open-data-sources", main);
    assert!(cx.update(|window, _| window.is_window_active()));
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(main.windows().len(), 2);
}

#[gpui_kit::test]
fn without_a_config_folder_it_says_so_and_stays_read_only(cx: &mut TestAppContext) {
    let (_, cx) = open_in(Backend::disconnected(), None, cx);
    click("open-data-sources", cx);
    let cx = sources_window(cx);

    assert_eq!(
        label("source-error", cx).as_deref(),
        Some("No configuration folder: can't save")
    );
    click("source-add", cx);
    assert_eq!(offered(cx), [""; 0]);
}

#[gpui_kit::test]
fn a_profile_that_does_not_load_is_reported_and_nothing_is_written(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-damaged");
    save(&folder, &["a"]);
    let damaged = folder.0.join("profiles/connection-b.json");
    std::fs::write(&damaged, "{").expect("the file is written");

    let (_, cx) = open(&folder, cx);

    let error = label("source-error", cx).expect("it says why");
    assert!(error.contains("connection-b.json"), "{error}");
    click("source-add", cx);
    assert_eq!(offered(cx), [""; 0]);
}

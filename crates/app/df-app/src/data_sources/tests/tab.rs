use super::{
    add, click, dialog_open, label, listed, names_on_disk, offered, on_disk, open, save, shows,
};
use crate::backend::Backend;
use crate::workspace::tests::{Folder, open_in};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};

#[gpui_kit::test]
fn a_failed_apply_says_why_and_keeps_what_was_not_written(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-failed");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);
    // Saved by someone else since the tab loaded.
    save(&folder, &["PostgreSQL"]);

    click("source-apply", cx);

    assert_eq!(
        label("source-error", cx).as_deref(),
        Some("there is already a connection called `PostgreSQL`")
    );
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(on_disk(&folder)[0].host, "db");

    // Nor does closing the tab, which stays to show why.
    click("close-data-sources", cx);
    click("close-sources-apply", cx);
    assert!(!dialog_open(cx));
    assert!(shows("source-error", cx));
}

#[gpui_kit::test]
fn closing_with_unsaved_changes_asks(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-closing");
    let (_, cx) = open(&folder, cx);
    add("postg", cx);

    click("close-data-sources", cx);
    assert!(dialog_open(cx));
    click("close-sources-cancel", cx);
    assert!(!dialog_open(cx));
    assert_eq!(listed(cx), ["PostgreSQL"]);

    click("close-data-sources", cx);
    click("close-sources-discard", cx);
    assert!(!shows("data-sources", cx));
    assert_eq!(names_on_disk(&folder), [""; 0]);

    click("open-data-sources", cx);
    assert_eq!(listed(cx), [""; 0]);
    add("postg", cx);
    click("close-data-sources", cx);
    click("close-sources-apply", cx);
    assert!(!shows("data-sources", cx));
    assert_eq!(names_on_disk(&folder), ["PostgreSQL"]);

    // With nothing unsaved it just closes.
    click("open-data-sources", cx);
    click("close-data-sources", cx);
    assert!(!dialog_open(cx));
    assert!(!shows("data-sources", cx));
}

#[gpui_kit::test]
fn the_tab_opens_once_and_is_not_saved_with_the_consoles(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-tab-once");
    let (workspace, cx) = open(&folder, cx);
    let saved_tabs = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.editors().read(cx).saved_tabs(cx)
        })
    };
    let active = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let console = workspace.editors().read(cx).active_console();
            console.map(|console| console.read(cx).name().to_string())
        })
    };
    assert_eq!(saved_tabs(cx).len(), 1);
    // The console it covers is not the one that runs.
    assert!(!shows("run", cx));
    assert_eq!(active(cx), None);

    add("postg", cx);
    click("new-console", cx);
    assert!(!shows("data-sources", cx));
    assert_eq!(active(cx).as_deref(), Some("Console 2"));

    // Its tab, clicked, covers the console again.
    let close_button = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("close-data-sources").bounds()
    });
    let name = point(close_button.left() - px(12.), close_button.center().y);
    cx.simulate_click(name, Modifiers::default());
    assert!(shows("data-sources", cx));
    assert_eq!(active(cx), None);
    click("new-console", cx);

    // Opening it again shows the one that is open, edits and all.
    click("open-data-sources", cx);
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert!(!shows(("close-console", 4_u64), cx));
    assert_eq!(saved_tabs(cx).len(), 3);

    click("close-data-sources", cx);
    click("close-sources-discard", cx);
    assert!(shows("run", cx));
    assert!(active(cx).is_some());
}

#[gpui_kit::test]
fn a_captured_layout_brings_the_tab_back(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-layout");
    let (first, cx) = open(&folder, cx);
    let layout = first.read_with(cx, |workspace, cx| workspace.layout(cx));

    let (second, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    cx.update(|window, cx| {
        second
            .update(cx, |workspace, cx| workspace.restore(layout, window, cx))
            .expect("the layout loads");
    });

    assert!(shows("data-sources", cx));
    click("close-data-sources", cx);
    assert!(!shows("data-sources", cx));
}

#[gpui_kit::test]
fn without_a_config_folder_it_says_so_and_stays_read_only(cx: &mut TestAppContext) {
    let (_, cx) = open_in(Backend::disconnected(), None, cx);
    click("open-data-sources", cx);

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

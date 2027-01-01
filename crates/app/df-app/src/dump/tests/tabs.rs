//! The output's tabs of the runs that go on at once.

use gpui_kit::ElementId;

use super::*;

/// Dumps the schema to `file` of `folder`.
fn dump_to(
    folder: &Folder,
    file: &str,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (ToolRequest, Reply) {
    choose(schema_id(), "dump", cx);
    fill(folder, cx);
    type_path("dump-path", &folder.0.join(file), cx);
    settle(commands, cx);
    run(commands, cx)
}

/// The output's tabs, by name.
fn tabs(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let tabs = window.within("output-tabs").find_all_by_role(Role::Tab);
        let names = tabs.iter().filter_map(|tab| tab.label());
        names.map(str::to_owned).collect()
    })
}

/// Clicks a tab of the output, by its place, or a button of one.
fn press_in_tabs(id: impl Into<ElementId>, cx: &mut VisualTestContext) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.within("output-tabs").click(id, cx);
    });
    cx.run_until_parked();
}

/// What the tool on screen said, and how it is going.
fn followed(cx: &mut VisualTestContext) -> (String, String) {
    press("tool-copy", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let status = label("tool-status", cx);
    (copied.expect("it is copied"), status.expect("it is shown"))
}

#[gpui_kit::test]
fn each_run_keeps_its_own_tab(cx: &mut TestAppContext) {
    let folder = Folder::new("dump-tabs");
    let (_, mut commands, cx) = open_listing(objects(), cx);
    let (one, one_reply) = dump_to(&folder, "one.sql", &mut commands, cx);
    let (two, two_reply) = dump_to(&folder, "two.sql", &mut commands, cx);
    assert_eq!(tabs(cx), ["Messages", "Dump one.sql", "Dump two.sql"]);
    one.messages.send("from one".into()).expect("it is read");
    two.messages.send("from two".into()).expect("it is read");
    let said = |file: &str, status: &str| {
        let text = format!("the command line\nfrom {file}");
        (text, status.to_owned())
    };
    assert_eq!(followed(cx), said("two", "Running…"), "the last started");
    press_in_tabs(1_usize, cx);
    assert_eq!(followed(cx), said("one", "Running…"));

    press("tool-stop", cx);
    assert!(one_reply.is_closed() && !two_reply.is_closed());
    assert_eq!(followed(cx), said("one", "Stopped"));
    press_in_tabs(2_usize, cx);
    assert_eq!(followed(cx), said("two", "Running…"));

    // A tab that is not on screen leaves the one that is.
    press_in_tabs(("close-shown", 1_usize), cx);
    assert_eq!(tabs(cx), ["Messages", "Dump two.sql"]);
    assert_eq!(followed(cx), said("two", "Running…"));

    // Closed while it runs, it goes on.
    press_in_tabs(("close-shown", 1_usize), cx);
    assert_eq!(tabs(cx), ["Messages"]);
    assert!(!two_reply.is_closed());
    drop(two);
    two_reply.send(Ok(ended(0, ""))).expect("it is waited for");
    assert_eq!(told(cx), Some(("Dumped two.sql".into(), String::new())));
}

#[gpui_kit::test]
fn a_restore_has_its_tab_beside_a_dump(cx: &mut TestAppContext) {
    let folder = Folder::new("restore-beside");
    let (workspace, mut commands, cx) = open_listing(objects(), cx);
    let (_dump, dump_reply) = dump_to(&folder, "one.sql", &mut commands, cx);
    choose(schema_id(), "restore", cx);
    fill_restore(&folder, "s.dump", "PGDMP and more", cx);
    settle_restore(&mut commands, cx);
    press("restore-run", cx);
    settle_job(&mut commands, cx);
    press("confirm-run", cx);
    let (restore, restore_reply) = sent(&mut commands, cx);
    assert_eq!(tabs(cx), ["Messages", "Dump one.sql", "Restore s.dump"]);
    restore
        .messages
        .send("restoring".into())
        .expect("it is read");
    let restoring = "the command line\nrestoring".to_owned();
    assert_eq!(followed(cx), (restoring, "Running…".into()));

    press("tool-stop", cx);
    assert!(restore_reply.is_closed() && !dump_reply.is_closed());
    // With no console to go back to, closing the tab on screen shows the other.
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    output.update(cx, |output, cx| output.show_console(None, cx));
    assert_eq!(label("tool-status", cx).as_deref(), Some("Stopped"));
    press_in_tabs(("close-shown", 1_usize), cx);
    assert_eq!(tabs(cx), ["Dump one.sql"]);
    assert_eq!(label("tool-status", cx).as_deref(), Some("Running…"));
}

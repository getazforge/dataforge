use df_core::CoreError;
use df_driver_api::{SchemaObjects, TableEntry};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Modifiers, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use crate::backend::{BrowseCommand, DdlRequest};
use crate::console::ConsolePanel;
use crate::explorer::tests::{
    Commands, SEP, browse, choose, click, details::toggle, dialog_open, objects, open_listing,
    open_menu, schema_id, table_id, view_id,
};
use crate::workspace::Workspace;

type Reply = oneshot::Sender<Result<String, CoreError>>;

const SCRIPT: &str = "create table s.t (id integer);\n";

/// [`objects`], and the table `p` with the partition `p1`, both shown.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let mut listed = objects();
    listed.tables.push(TableEntry {
        name: "p".into(),
        partitions: vec!["p1".into()],
        partitioned: true,
    });
    open_listing(
        SchemaObjects {
            materialized_views: vec!["m".into()],
            ..listed
        },
        cx,
    )
}

fn matview_id() -> SharedString {
    format!("0{SEP}t{SEP}s{SEP}m").into()
}

fn routine_id() -> SharedString {
    format!("0{SEP}r{SEP}s{SEP}0").into()
}

/// Opens the menu of `node` and its Generate SQL submenu, and chooses Generate DDL.
fn choose_ddl(node: SharedString, cx: &mut VisualTestContext) {
    open_menu(node, cx);
    let submenu = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find_by_label("Generate SQL").bounds().center()
    });
    cx.simulate_mouse_move(submenu, None, Modifiers::none());
    click("generate_ddl".into(), cx);
}

fn ddl_request(commands: &mut Commands) -> (DdlRequest, Reply) {
    let BrowseCommand::GenerateDdl(_, request, reply) = browse(commands) else {
        panic!("expected a script to be read");
    };
    (request, reply)
}

fn active(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ConsolePanel> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        editors.active_console().expect("a console").clone()
    })
}

/// The active console's title, text and whether it has the focus.
fn console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, String, bool) {
    let console = active(workspace, cx);
    cx.update(|window, cx| {
        let console = console.read(cx);
        let editor = console.editor();
        (
            console.name().to_string(),
            editor.read(cx).value().to_string(),
            editor.focus_handle(cx).is_focused(window),
        )
    })
}

fn requests() -> [(SharedString, DdlRequest, &'static str); 4] {
    let text = str::to_owned;
    [
        (
            table_id(),
            DdlRequest::Table {
                schema: text("s"),
                table: text("t"),
                target_schema: text("s"),
            },
            "t.sql",
        ),
        (
            view_id(),
            DdlRequest::View {
                schema: text("s"),
                name: text("My View"),
            },
            "My View.sql",
        ),
        (
            matview_id(),
            DdlRequest::View {
                schema: text("s"),
                name: text("m"),
            },
            "m.sql",
        ),
        (
            schema_id(),
            DdlRequest::Schema { schema: text("s") },
            "s.sql",
        ),
    ]
}

#[gpui_kit::test]
fn each_kinds_script_opens_in_a_new_focused_console_and_nothing_runs(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    for (node, expected, title) in requests() {
        let before = active(&workspace, cx).entity_id();
        choose_ddl(node, cx);
        let (request, reply) = ddl_request(&mut commands);
        assert_eq!(request, expected);
        assert_eq!(active(&workspace, cx).entity_id(), before, "not yet");

        reply.send(Ok(SCRIPT.into())).expect("the explorer waits");

        assert_eq!(
            console(&workspace, cx),
            (title.to_owned(), SCRIPT.to_owned(), true)
        );
        assert_ne!(active(&workspace, cx).entity_id(), before);
        assert!(commands.try_recv().is_err(), "nothing runs");
    }
}

#[gpui_kit::test]
fn the_palette_generates_the_selected_objects_script(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    for (node, expected, title) in requests() {
        click(node, cx);
        // Clicking a relation also opens its data.
        while commands.try_recv().is_ok() {}
        crate::palette::tests::run_command("generate ddl", cx);
        let (request, reply) = ddl_request(&mut commands);
        assert_eq!(request, expected);

        reply.send(Ok(SCRIPT.into())).expect("the explorer waits");

        assert_eq!(
            console(&workspace, cx),
            (title.to_owned(), SCRIPT.to_owned(), true)
        );
    }
}

#[gpui_kit::test]
fn a_partition_and_a_routine_have_no_ddl_to_generate(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    toggle(format!("0{SEP}t{SEP}s{SEP}p").into(), cx);
    click(format!("0{SEP}g{SEP}s{SEP}p{SEP}partitions").into(), cx);

    for node in [format!("0{SEP}t{SEP}s{SEP}p1").into(), routine_id()] {
        click(node.clone(), cx);
        while commands.try_recv().is_ok() {}
        assert!(!crate::palette::tests::command_enabled("Generate DDL", cx));

        choose_ddl(node, cx);
        assert!(commands.try_recv().is_err());
        cx.simulate_keystrokes("escape escape");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_failure_opens_no_console_and_is_logged(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let before = active(&workspace, cx).entity_id();
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    // A closed dock would hide the message.
    click("toggle-output".into(), cx);

    choose_ddl(view_id(), cx);
    let (_, reply) = ddl_request(&mut commands);
    reply
        .send(Err(CoreError::ObjectNotFound("view s.My View".into())))
        .expect("the explorer waits");
    cx.run_until_parked();

    assert_eq!(active(&workspace, cx).entity_id(), before);
    assert_eq!(
        logged(&workspace, cx),
        [(
            r#"Generate DDL s."My View""#.to_owned(),
            r#"Failed("view s.My View was not found")"#.to_owned()
        )]
    );
    assert!(!output.read_with(cx, |output, _| output.table_selected()));
    assert!(crate::workspace::tests::shown(cx)[2]);
}

#[gpui_kit::test]
fn a_failure_with_every_console_closed_is_still_logged(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click_close(cx);

    choose_ddl(schema_id(), cx);
    let (_, reply) = ddl_request(&mut commands);
    reply
        .send(Err(CoreError::NoDdl("s.t".into())))
        .expect("the explorer waits");

    let [(what, _)] = &logged(&workspace, cx)[..] else {
        panic!("one message");
    };
    assert_eq!(what, "Generate DDL s");
}

#[gpui_kit::test]
fn a_script_that_arrives_behind_a_dialog_leaves_it_the_focus(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    choose_ddl(table_id(), cx);
    let (_, reply) = ddl_request(&mut commands);
    choose(view_id(), "rename", cx);

    reply.send(Ok(SCRIPT.into())).expect("the explorer waits");

    let (title, _, focused) = console(&workspace, cx);
    assert_eq!((title.as_str(), focused), ("t.sql", false));
    assert!(dialog_open(cx));
}

fn click_close(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", 1u64), cx);
    });
    cx.run_until_parked();
}

/// What the console on screen in the output dock logged.
fn logged(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx);
        let entries = output.console().expect("a console shows").read(cx).log();
        entries
            .entries()
            .iter()
            .map(|entry| (entry.statement.clone(), format!("{:?}", entry.outcome)))
            .collect()
    })
}

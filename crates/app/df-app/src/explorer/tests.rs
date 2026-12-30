use df_core::commands;
use df_core::connection::{BundledDriver, search_engines};
use df_core::{CoreError, ObjectKind};
use df_driver_api::{Engine, RoutineEntry, RoutineKind, SchemaObjects, TableEntry};
use gpui_kit::component::WindowExt;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{Entity, Focusable, Role, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;

use super::menu::{Entry, entries};
pub(crate) use super::transfer::tests::{describe, sample};
use crate::backend::{Backend, BrowseCommand, Command};
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

mod bookmarks;
pub(super) mod details;
mod documentation;
mod empty_state;
mod engine_picker;
mod folders;
mod full_text;
mod new_popup;
mod production;
mod routines;
mod schema_chooser;
mod tools;

pub(crate) type Commands = UnboundedReceiver<Command>;

pub(crate) const SEP: char = '\u{1f}';

/// The names of the engines with a bundled driver, in the order of the catalogue.
fn bundled_engines() -> Vec<String> {
    search_engines("")
        .iter()
        .map(BundledDriver::display_name)
        .collect()
}

/// A window whose explorer lists the schema `s`, expanded, with one object of each kind.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    open_listing(objects(), cx)
}

/// [`open`] with these objects in `s`.
pub(crate) fn open_listing(
    objects: SchemaObjects,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(vec!["s".into()])).expect("the panel waits");
    cx.run_until_parked();
    click(schema_id(), cx);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects)).expect("the panel waits");
    for group in ["tables", "views", "materialized views", "routines"] {
        click(format!("0{SEP}g{SEP}s{SEP}{group}").into(), cx);
    }
    (workspace, commands, cx)
}

pub(crate) fn objects() -> SchemaObjects {
    SchemaObjects {
        tables: vec![TableEntry {
            name: "t".into(),
            ..TableEntry::default()
        }],
        views: vec!["My View".into()],
        materialized_views: vec!["m".into()],
        routines: vec![
            routine("f", RoutineKind::Function, ""),
            routine("p", RoutineKind::Procedure, ""),
        ],
    }
}

fn routine(name: &str, kind: RoutineKind, arguments: &str) -> RoutineEntry {
    RoutineEntry {
        name: name.into(),
        kind,
        arguments: arguments.into(),
    }
}

pub(super) fn routine_id(position: usize) -> SharedString {
    format!("0{SEP}r{SEP}s{SEP}{position}").into()
}

pub(super) fn schema_id() -> SharedString {
    format!("0{SEP}s{SEP}s").into()
}

pub(crate) fn table_id() -> SharedString {
    format!("0{SEP}t{SEP}s{SEP}t").into()
}

pub(super) fn view_id() -> SharedString {
    format!("0{SEP}t{SEP}s{SEP}My View").into()
}

/// The next command the explorer sent, skipping the consoles'.
pub(crate) fn browse(commands: &mut Commands) -> BrowseCommand {
    loop {
        let command = commands.try_recv().expect("the explorer sent a command");
        if let Command::Browse(command) = command {
            return command;
        }
    }
}

/// Answers with [`objects`] for every schema the explorer lists by itself, until it asks
/// for no more.
pub(crate) fn list_in_background(commands: &mut Commands, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    while let Ok(command) = commands.try_recv() {
        if let Command::Browse(BrowseCommand::Schema(_, reply)) = command {
            reply.send(Ok(objects())).expect("the explorer waits");
        }
        cx.run_until_parked();
    }
}

pub(crate) fn click(id: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

pub(crate) fn press(id: &'static str, cx: &mut VisualTestContext) {
    click(id.into(), cx);
}

/// Right-clicks a node and returns once its menu is drawn.
pub(super) fn open_menu(node: SharedString, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(node, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

pub(crate) fn choose(node: SharedString, command: &'static str, cx: &mut VisualTestContext) {
    open_menu(node, cx);
    press(command, cx);
}

/// The accessible label of the element, if it is on screen.
pub(crate) fn label(id: &'static str, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let element = window.try_find(id)?;
        element.label().map(str::to_owned)
    })
}

pub(crate) fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

/// The statement sent to run, and the sender of its result.
fn run_request(
    commands: &mut Commands,
) -> (String, tokio::sync::oneshot::Sender<Result<(), CoreError>>) {
    let BrowseCommand::RunAction(confirmation, reply) = browse(commands) else {
        panic!("expected a statement to run");
    };
    (confirmation.statement().to_owned(), reply)
}

#[gpui_kit::test]
fn each_nodes_menu_draws_its_kinds_commands_in_order(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    let cases = [
        (schema_id(), ObjectKind::Schema),
        (table_id(), ObjectKind::Table),
        (view_id(), ObjectKind::View),
        (
            format!("0{SEP}t{SEP}s{SEP}m").into(),
            ObjectKind::MaterializedView,
        ),
        (routine_id(0), ObjectKind::Routine),
    ];
    for (node, kind) in cases {
        open_menu(node, cx);
        // A submenu's commands are not drawn until it opens.
        let expected: Vec<&str> = entries(&kind)
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(command) => Some(command.title()),
                _ => None,
            })
            .collect();
        let titles: Vec<&str> = commands::commands().iter().map(|c| c.title()).collect();
        let drawn: Vec<String> = cx.update(|window, _| {
            // The buttons above the tree have some of the same names.
            window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .filter_map(|element| element.label())
                .filter(|label| titles.contains(label))
                .map(str::to_owned)
                .collect()
        });
        assert_eq!(drawn, expected, "{kind:?}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn copy_puts_the_name_and_the_quoted_qualified_name_on_the_clipboard(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    let clipboard =
        |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|item| item.text());

    choose(view_id(), "copy_name", cx);
    assert_eq!(clipboard(cx).as_deref(), Some("My View"));

    choose(view_id(), "copy_qualified_name", cx);
    assert_eq!(clipboard(cx).as_deref(), Some(r#"s."My View""#));
}

#[gpui_kit::test]
fn open_data_opens_the_table_and_refresh_lists_the_schema(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    choose(table_id(), "open_data", cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::OpenTable(schema, table, _) if schema == "s" && table == "t"
    ));
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    assert!(output.read_with(cx, |output, _| output.table_selected()));

    choose(table_id(), "refresh", cx);
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn new_query_opens_a_focused_console(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);

    choose(schema_id(), "new_query", cx);

    let editors = workspace.read_with(cx, |workspace, _| workspace.editors().clone());
    cx.update(|window, cx| {
        let console = editors
            .read(cx)
            .active_console()
            .expect("a console")
            .read(cx);
        assert_eq!(console.name().as_ref(), "Console 2");
        assert!(console.editor().focus_handle(cx).is_focused(window));
    });
}

#[gpui_kit::test]
fn drop_shows_its_statement_and_cascade_changes_it(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(table_id(), "drop", cx);

    assert!(dialog_open(cx));
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table s.t")
    );
    press("cascade", cx);
    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("drop table s.t cascade")
    );
}

#[gpui_kit::test]
fn truncate_offers_to_restart_identity(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(table_id(), "truncate", cx);
    press("restart-identity", cx);

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some("truncate table s.t restart identity")
    );
}

#[gpui_kit::test]
fn renames_statement_follows_the_typed_name(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);

    choose(view_id(), "rename", cx);
    // The old name is selected, so typing replaces it.
    cx.update(|window, cx| window.input("Older", cx));

    assert_eq!(
        label("confirm-statement", cx).as_deref(),
        Some(r#"alter view s."My View" rename to "Older""#)
    );
}

#[gpui_kit::test]
fn cancel_sends_nothing(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("confirm-cancel", cx);

    assert!(!dialog_open(cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn run_sends_the_statement_shown_and_then_lists_the_schema(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("cascade", cx);
    let shown = label("confirm-statement", cx);
    press("confirm-run", cx);
    let (statement, reply) = run_request(&mut commands);
    assert_eq!(Some(statement), shown);
    assert!(
        commands.try_recv().is_err(),
        "nothing else until it answers"
    );

    reply.send(Ok(())).expect("the explorer waits");

    assert!(!dialog_open(cx));
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "s"
    ));
}

#[gpui_kit::test]
fn a_schema_drop_lists_the_schemas_again(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(schema_id(), "drop", cx);
    press("confirm-run", cx);
    let (statement, reply) = run_request(&mut commands);
    assert_eq!(statement, "drop schema s");
    reply.send(Ok(())).expect("the explorer waits");
    cx.run_until_parked();

    assert!(matches!(browse(&mut commands), BrowseCommand::Schemas(_)));
}

#[gpui_kit::test]
fn a_servers_error_stays_in_the_dialog_and_cancel_stops_a_run(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);

    choose(table_id(), "drop", cx);
    press("confirm-run", cx);
    let (_, reply) = run_request(&mut commands);
    // While it runs, the dialog stays and Cancel asks the server to stop.
    cx.simulate_keystrokes("escape");
    press("confirm-cancel", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopAction));
    assert!(dialog_open(cx));

    reply
        .send(Err(CoreError::UnexpectedResult("still in use".into())))
        .expect("the explorer waits");

    let error = label("confirm-error", cx).expect("the error shows");
    assert!(error.contains("still in use"), "{error}");
    assert!(dialog_open(cx));
    assert!(
        commands.try_recv().is_err(),
        "a failure lists nothing again"
    );
}

#[gpui_kit::test]
fn an_option_the_engine_lacks_is_refused_and_cannot_run(cx: &mut TestAppContext) {
    let (mut commands, cx) = super::mysql_tests::open(Engine::Sqlite, cx);

    choose(table_id(), "drop", cx);
    press("cascade", cx);

    assert_eq!(label("confirm-statement", cx), None);
    let refusal = label("confirm-refusal", cx).expect("the refusal shows");
    assert!(refusal.contains("cascade"), "{refusal}");
    press("confirm-run", cx);
    assert!(commands.try_recv().is_err());
}

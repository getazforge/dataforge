//! Several data sources in one window: what is run or changed goes to the source its tab
//! shows, and to no other. Each source here has a table of the same name.

mod actions;
mod saved;

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use df_core::connection::{PasswordStorage, ProfileStore};
use df_core::grid::Window as RowWindow;
use df_core::keymap::Action;
use df_core::workspace::{Caret, SavedTab, WorkspaceStore};
use df_core::{CoreError, ScriptRun, TxState};
use df_driver_api::{Column, Engine, KeyContent, KeyValue};
use forge_secrets::MemoryStore;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use crate::backend::tests::profile;
use crate::backend::{
    Backend, BrowseCommand, Command, KeyAt, Page, QueryCommand, RunReport, SourceKey, Sources,
    TxReport, TxRequest, profile_store,
};
use crate::data_sources::tests::{click, label, shows};
use crate::explorer::Connection;
use crate::explorer::tests::{SEP, choose, list_in_background, objects};
use crate::notifications;
use crate::palette::tests::{chord, keys, labels, type_in};
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in, write};

type Commands = UnboundedReceiver<Command>;

/// It names its rows, so it runs without being asked about.
const CHANGE: &str = "delete from s.t where id = 1";

const NORTH: &str = "1";
const SOUTH: &str = "2";

fn key(source: &str) -> SourceKey {
    SourceKey::read(source).expect("a number")
}

/// The id in the explorer of the node `id` of the source.
fn node(source: &str, id: &str) -> SharedString {
    format!("{source}{SEP}{id}").into()
}

fn root(source: &str) -> SharedString {
    node(source, "source")
}

/// A window with the sources `north` and `south`, and what is asked of each. The console
/// it opens with is on the first.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, [Commands; 2], &mut VisualTestContext) {
    let (north, asked_north) = Backend::fake_as(key(NORTH), "north", Engine::Postgres);
    let (south, asked_south) = Backend::fake_as(key(SOUTH), "south", Engine::MySql);
    let (workspace, cx) = open_in(vec![north, south], None, cx);
    (workspace, [asked_north, asked_south], cx)
}

/// Everything asked since the last call.
fn asked(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<Command> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok()).collect()
}

/// What the answer to the source's first question, its schemas, is sent to.
fn connecting(
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> oneshot::Sender<Result<Vec<String>, CoreError>> {
    let schemas = asked(commands, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::Schemas(reply)) => Some(reply),
            _ => None,
        });
    schemas.expect("the source is connected to")
}

/// Answers with the schema `s`, which holds the table `t`.
fn connect(commands: &mut Commands, cx: &mut VisualTestContext) {
    let schemas = connecting(commands, cx);
    schemas.send(Ok(vec!["s".into()])).expect("it waits");
    list_in_background(commands, cx);
}

fn refuse(commands: &mut Commands, cx: &mut VisualTestContext) {
    let refused = CoreError::UnexpectedResult("refused".into());
    let schemas = connecting(commands, cx);
    schemas.send(Err(refused)).expect("it waits");
    cx.run_until_parked();
}

/// What was run since the last call.
fn runs(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<String> {
    let asked = asked(commands, cx).into_iter();
    let runs = asked.filter_map(|command| match command {
        Command::Query(QueryCommand::Run { sql, .. }) => Some(sql),
        _ => None,
    });
    runs.collect()
}

/// Runs the active console and answers that its transaction stays open.
fn begin(commands: &mut Commands, cx: &mut VisualTestContext) {
    click("run", cx);
    let run = asked(commands, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Query(QueryCommand::Run { reply, .. }) => Some(reply),
            _ => None,
        });
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: Vec::new(),
            not_run: 0,
            transaction: None,
        },
        tx_state: TxState::InTransaction,
    };
    let sent = run.expect("it runs there").send(Ok(report));
    sent.expect("the console waits");
    cx.run_until_parked();
}

/// Chooses the source at `position` in the console's toolbar.
fn choose_source(position: usize, cx: &mut VisualTestContext) {
    click("console-source", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.within("popup-menu").click(position, cx);
    });
    cx.run_until_parked();
}

fn console_source(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console").read(cx).backend().source_name()
    })
}

fn connection(
    source: &str,
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Connection> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).connection(key(source))
    })
}

/// The table on screen, as `name [source]`, and whether it has changes to submit.
fn table(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, bool) {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let output = workspace.output().read(cx);
        let open = output.table_opened(cx).expect("a table is open");
        let name = format!("{open} [{}]", open.source.source_name());
        (name, output.unsent_table(cx).is_some())
    })
}

/// Expands the source and opens its table `s.t`, with one change waiting.
fn open_table(source: &str, commands: &mut Commands, cx: &mut VisualTestContext) {
    if !shows(node(source, &format!("s{SEP}s")), cx) {
        click(root(source), cx);
        connect(commands, cx);
    }
    click(node(source, &format!("s{SEP}s")), cx);
    click(node(source, &format!("g{SEP}s{SEP}tables")), cx);
    click(node(source, &format!("t{SEP}s{SEP}t")), cx);
    let opened = asked(commands, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::OpenTable(_, _, reply)) => Some(reply),
            _ => None,
        });
    let mut page = Page::from(RowWindow {
        columns: vec![Column {
            name: "id".into(),
            type_name: "int4".into(),
        }],
        rows: vec![vec![Some("1".into())]],
        first_row: 0,
        has_more: false,
    });
    page.pending = 1;
    page.deleted = vec![0];
    let sent = opened.expect("it opens there").send(Ok(page));
    sent.expect("the grid waits");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn only_the_source_that_is_used_connects(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);

    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Closed));
    assert!(asked(&mut south, cx).is_empty());

    // The first never answers, and the second connects all the same.
    click(root(SOUTH), cx);
    connect(&mut south, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Open));
    connect(&mut north, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Open));
}

#[gpui_kit::test]
fn a_source_that_failed_says_why_until_it_is_tried_again(cx: &mut TestAppContext) {
    let (workspace, [mut north, _], cx) = open(cx);
    let error = node(NORTH, "error");
    refuse(&mut north, cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Failed));
    assert!(shows(error.clone(), cx));

    choose(root(NORTH), "source-connect", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
    assert!(!shows(error, cx));
    connect(&mut north, cx);
    assert!(shows(node(NORTH, &format!("s{SEP}s")), cx));
}

#[gpui_kit::test]
fn a_console_runs_on_the_source_it_shows_and_on_no_other(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    write(&workspace, CHANGE, cx);

    click("run", cx);
    assert_eq!(runs(&mut north, cx), [CHANGE]);
    assert!(asked(&mut south, cx).is_empty());

    choose_source(1, cx);
    assert_eq!(console_source(&workspace, cx), "south");
    assert_eq!(label("console-source", cx).as_deref(), Some("south"));
    click("run", cx);
    assert_eq!(runs(&mut south, cx), [CHANGE]);
    // The session it left has ended, and nothing more is sent there.
    let left = asked(&mut north, cx);
    assert!(matches!(
        left.as_slice(),
        [Command::Query(QueryCommand::Close(1))]
    ));

    // The first one's tab goes on where it was while another console is on the second.
    click(root(NORTH), cx);
    click("new-console", cx);
    assert_eq!(console_source(&workspace, cx), "north");
}

#[gpui_kit::test]
fn a_new_console_takes_the_source_selected_in_the_explorer(cx: &mut TestAppContext) {
    let (workspace, _asked, cx) = open(cx);

    click(root(SOUTH), cx);
    click("new-console", cx);
    assert_eq!(console_source(&workspace, cx), "south");

    choose(root(NORTH), "source-new-console", cx);
    assert_eq!(console_source(&workspace, cx), "north");
}

#[gpui_kit::test]
fn an_open_transaction_is_asked_about_before_the_source_changes(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    begin(&mut north, cx);

    choose_source(1, cx);
    assert_eq!(
        label("close-question", cx).as_deref(),
        Some("Open transaction on north")
    );
    click("close-cancel", cx);
    assert_eq!(console_source(&workspace, cx), "north");

    choose_source(1, cx);
    click("close-rollback", cx);
    let ended = asked(&mut north, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Query(QueryCommand::Transaction {
                request: TxRequest::Close(_),
                reply,
                ..
            }) => Some(reply),
            _ => None,
        });
    assert_eq!(
        console_source(&workspace, cx),
        "north",
        "not before it ends"
    );
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    let sent = ended.expect("it is rolled back").send(Ok(report));
    sent.expect("the console waits");
    assert_eq!(console_source(&workspace, cx), "south");
    assert!(runs(&mut south, cx).is_empty());
}

#[gpui_kit::test]
fn changes_are_submitted_to_the_source_of_the_table(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    connect(&mut north, cx);
    open_table(SOUTH, &mut south, cx);
    assert_eq!(table(&workspace, cx), ("s.t [south]".into(), true));
    asked(&mut north, cx);

    // The table of the same name on the other source does not take these changes.
    click(node(NORTH, &format!("s{SEP}s")), cx);
    click(node(NORTH, &format!("g{SEP}s{SEP}tables")), cx);
    click(node(NORTH, &format!("t{SEP}s{SEP}t")), cx);
    assert_eq!(table(&workspace, cx).0, "s.t [south]");
    assert!(asked(&mut north, cx).is_empty());
    click("switch-submit", cx);

    let submitted = |asked: Vec<Command>| {
        let mut asked = asked.into_iter();
        asked.any(|command| matches!(command, Command::Browse(BrowseCommand::Submit(..))))
    };
    assert!(submitted(asked(&mut south, cx)));
    assert!(asked(&mut north, cx).is_empty());
}

#[gpui_kit::test]
fn disconnecting_asks_what_may_be_lost_and_ends_only_that_source(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    connect(&mut north, cx);
    write(&workspace, CHANGE, cx);
    begin(&mut north, cx);
    click(root(SOUTH), cx);
    connect(&mut south, cx);

    choose(root(NORTH), "source-disconnect", cx);
    assert!(shows("layout-submit", cx));
    click("layout-cancel", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Open));

    choose(root(NORTH), "source-disconnect", cx);
    click("layout-submit", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Closed));
    assert_eq!(connection(SOUTH, &workspace, cx), Some(Connection::Open));
    let ended = asked(&mut north, cx);
    assert!(matches!(ended.last(), Some(Command::EndSessions)));
    assert!(asked(&mut south, cx).is_empty());
    assert!(!shows(node(NORTH, &format!("s{SEP}s")), cx));

    // A run uses it again.
    click("run", cx);
    assert_eq!(connection(NORTH, &workspace, cx), Some(Connection::Opening));
}

#[gpui_kit::test]
fn a_name_is_looked_for_on_every_source_and_only_there_opens(cx: &mut TestAppContext) {
    let (workspace, [mut north, mut south], cx) = open(cx);
    connect(&mut north, cx);
    click(root(SOUTH), cx);
    connect(&mut south, cx);

    keys(&chord(Action::FindObject), cx);
    type_in("t", cx);
    let found = labels(cx);
    let tables = found.iter().filter(|label| label.starts_with("t, "));
    let tables: Vec<_> = tables.collect();
    assert_eq!(tables, ["t, s, north, table", "t, s, south, table"]);
    keys("down", cx);
    keys("secondary-enter", cx);

    assert_eq!(table(&workspace, cx).0, "s.t [south]");
    assert!(asked(&mut north, cx).is_empty());
}

#[gpui_kit::test]
fn a_key_read_before_its_source_disconnected_cannot_be_changed(cx: &mut TestAppContext) {
    let (redis, mut commands) = Backend::fake_as(key(NORTH), "north", Engine::Redis);
    let (workspace, cx) = open_in(redis.clone(), None, cx);
    let at = KeyAt {
        database: "0".into(),
        key: b"k".to_vec(),
    };
    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    output.update(cx, |output, cx| output.open_key(redis, at, cx));
    let read = asked(&mut commands, cx)
        .into_iter()
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::OpenKey(_, reply)) => Some(reply),
            _ => None,
        });
    let value = KeyValue {
        content: KeyContent::Hash(vec![(b"f".to_vec(), b"v".to_vec())]),
        expires_in: None,
        has_more: false,
    };
    let sent = read.expect("the key is read").send(Ok(value));
    sent.expect("the viewer waits");
    assert!(shows("key-type", cx));

    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    sources.update(cx, |sources, cx| sources.disconnect(key(NORTH), cx));

    assert!(!shows("key-type", cx));
}

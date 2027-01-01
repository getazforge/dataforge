//! The list of open sessions, and closing one from it.

use df_core::CloseAnswer;

use super::*;
use crate::backend::Opener;
use crate::backend::tests::listed_session;
use crate::editor_area::tests::{choose_manual, end_run, ending_sent, start_run};
use crate::palette::tests::run_command;

/// The source `name`, as the window has it.
fn source(workspace: &Entity<Workspace>, name: &str, cx: &mut VisualTestContext) -> Backend {
    workspace.read_with(cx, |workspace, cx| workspace.sources().read(cx).named(name))
}

/// The source, the opener and the transaction of each row, without its time.
fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<[String; 3]> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let sessions = workspace.output().read(cx).sessions();
        let rows = sessions.expect("they are listed").read(cx).rows(cx);
        let cells = |row: Vec<String>| {
            let what = row[2].split(" · ").next().unwrap_or_default();
            [row[0].clone(), row[1].clone(), what.to_owned()]
        };
        rows.into_iter().map(cells).collect()
    })
}

fn row(source: &str, opener: &str, transaction: &str) -> [String; 3] {
    [source, opener, transaction].map(str::to_owned)
}

fn select(row: usize, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    workspace.update(cx, |workspace, cx| {
        let sessions = workspace.output().read(cx).sessions().cloned();
        sessions
            .expect("they are listed")
            .update(cx, |sessions, cx| sessions.select(row, cx));
    });
}

#[gpui_kit::test]
fn a_console_in_a_transaction_is_asked_about_before_its_session_closes(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    begin(&mut north, cx);
    let [on_north, on_south] = ["north", "south"].map(|name| source(&workspace, name, cx));
    let console = listed_session(&on_north, Opener::Console(1));
    let explorer = listed_session(&on_north, Opener::Explorer);

    run_command("Sessions", cx);
    let _other = listed_session(&on_south, Opener::Explorer);
    let in_transaction = row("north", "Console 1", "In transaction");
    let (north_explorer, south_explorer) =
        (row("north", "Explorer", ""), row("south", "Explorer", ""));
    assert_eq!(
        rows(&workspace, cx),
        [
            in_transaction.clone(),
            north_explorer,
            south_explorer.clone()
        ]
    );

    select(0, &workspace, cx);
    keys("delete", cx);
    assert_eq!(
        label("close-question", cx).as_deref(),
        Some("Open transaction on north")
    );
    click("close-cancel", cx);
    assert!(asked(&mut north, cx).is_empty());

    click("close-session", cx);
    click("close-commit", cx);
    let ended = ending(&mut north, cx);
    assert!(!shows("console-disconnected", cx), "not before it ends");
    ended.send(Ok(ENDED)).expect("the console waits");
    let closed = asked(&mut north, cx);
    assert!(matches!(
        closed.as_slice(),
        [Command::Query(QueryCommand::Close(1))]
    ));
    assert!(shows("console-disconnected", cx));
    assert_eq!(
        label(("tab-transaction", 1_u64), cx).as_deref(),
        Some("Disconnected")
    );

    drop((console, explorer));
    assert_eq!(rows(&workspace, cx), [south_explorer]);
    // Its next run opens another.
    click("run", cx);
    assert_eq!(runs(&mut north, cx), [CHANGE]);
    assert!(!shows("console-disconnected", cx));
}

const RUNNING: &str = "Statement running on north; its transaction will be rolled back";

/// The session of the console ended, and nothing was committed or rolled back for it: all
/// that follows is the mode, asked of the next one.
fn assert_closed_in_manual(commands: &mut Commands, cx: &mut VisualTestContext) {
    assert!(matches!(
        asked(commands, cx).as_slice(),
        [
            Command::Query(QueryCommand::Close(1)),
            Command::Query(QueryCommand::Transaction {
                request: TxRequest::SetMode(_),
                ..
            })
        ]
    ));
}

/// Lists the sessions with the row of the first console selected.
fn select_console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    run_command("Sessions", cx);
    select(0, workspace, cx);
}

#[gpui_kit::test]
fn a_statement_running_in_manual_mode_is_asked_about(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    choose_manual(&mut north, cx);
    let run = start_run(&mut north, cx);
    let on_north = source(&workspace, "north", cx);
    let _console = listed_session(&on_north, Opener::Console(1));
    select_console(&workspace, cx);

    keys("delete", cx);
    assert_eq!(label("close-question", cx).as_deref(), Some(RUNNING));
    let lost = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).lost_with(key(NORTH), cx)
    });
    assert_eq!(
        lost,
        ["Console 1 is running a statement; its transaction will be rolled back"]
    );
    click("close-cancel", cx);
    assert!(asked(&mut north, cx).is_empty(), "the run goes on");

    // The run ends while the question is on screen.
    click("close-session", cx);
    end_run(run, TxState::InTransaction, cx);
    assert_eq!(
        label("close-question", cx).as_deref(),
        Some("Open transaction on north")
    );
    click("close-commit", cx);
    let (request, reply) = ending_sent(&mut north, cx).expect("it is committed");
    assert_eq!(request, TxRequest::Close(CloseAnswer::Commit));
    reply.send(Ok(ENDED)).expect("the console waits");
    assert_closed_in_manual(&mut north, cx);
}

#[gpui_kit::test]
fn a_run_that_ends_with_nothing_open_leaves_nothing_to_roll_back(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    choose_manual(&mut north, cx);
    let run = start_run(&mut north, cx);
    let on_north = source(&workspace, "north", cx);
    let _console = listed_session(&on_north, Opener::Console(1));
    select_console(&workspace, cx);

    keys("delete", cx);
    end_run(run, TxState::Idle, cx);
    assert_eq!(
        label("close-question", cx).as_deref(),
        Some("No open transaction on north")
    );
    click("close-rollback", cx);
    assert_closed_in_manual(&mut north, cx);
}

#[gpui_kit::test]
fn a_console_with_nothing_to_lose_closes_without_a_question(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    write(&workspace, CHANGE, cx);
    let on_north = source(&workspace, "north", cx);
    let _console = listed_session(&on_north, Opener::Console(1));

    // Running in automatic mode.
    let run = start_run(&mut north, cx);
    select_console(&workspace, cx);
    keys("delete", cx);
    assert!(!shows("close-cancel", cx));
    assert!(matches!(
        asked(&mut north, cx).as_slice(),
        [Command::Query(QueryCommand::Close(1))]
    ));

    // Its reply goes with the session.
    drop(run);

    // Idle in manual mode.
    choose_manual(&mut north, cx);
    click("close-session", cx);
    assert!(!shows("close-cancel", cx));
    assert_closed_in_manual(&mut north, cx);
}

#[gpui_kit::test]
fn a_table_with_changes_is_asked_about_before_its_session_closes(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    connect(&mut north, cx);
    open_table(NORTH, &mut north, cx);
    let on_north = source(&workspace, "north", cx);
    let first = listed_session(&on_north, Opener::Explorer);
    let _table = listed_session(&on_north, Opener::Table);
    run_command("Sessions", cx);
    select(1, &workspace, cx);

    // The selection stays on its session when one before it goes.
    drop(first);
    assert_eq!(rows(&workspace, cx), [row("north", "s.t", "")]);
    click("close-session", cx);
    assert!(shows("layout-submit", cx));
    click("layout-cancel", cx);
    assert_eq!(table(&workspace, cx), ("s.t [north]".into(), true));
    assert!(asked(&mut north, cx).is_empty());

    click("close-session", cx);
    click("layout-submit", cx);
    let closed = asked(&mut north, cx);
    assert!(matches!(
        closed.as_slice(),
        [Command::Browse(BrowseCommand::CloseSession(
            _,
            Opener::Table
        ))]
    ));
    assert!(!table(&workspace, cx).1);
}

#[gpui_kit::test]
fn a_session_with_nothing_open_closes_without_a_question(cx: &mut TestAppContext) {
    let (workspace, [mut north, _south], cx) = open(cx);
    asked(&mut north, cx);
    let on_north = source(&workspace, "north", cx);
    let _explorer = listed_session(&on_north, Opener::Explorer);
    run_command("Sessions", cx);

    // Nothing is selected yet.
    keys("delete", cx);
    assert!(asked(&mut north, cx).is_empty());
    keys("down", cx);
    keys("delete", cx);
    let closed = asked(&mut north, cx);
    assert!(matches!(
        closed.as_slice(),
        [Command::Browse(BrowseCommand::CloseSession(
            _,
            Opener::Explorer
        ))]
    ));
}

//! Explain, from the console's button to its output, against the fake backend.

use df_core::{CoreError, TxState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use crate::backend::{Backend, Command, PlanReport, QueryCommand};
use crate::console::ConsolePanel;
use crate::output::log::Outcome;
use crate::output::{ConsoleOutput, View};
use crate::workspace::Workspace;
use crate::workspace::tests::{click, open_with, shown};

type Commands = UnboundedReceiver<Command>;
type Reply = oneshot::Sender<Result<PlanReport, CoreError>>;

const PLAN: &str = "Sort  (cost=1.02..1.03 rows=1 width=8)
  Sort Key: id
  ->  Seq Scan on orders  (cost=0.00..1.01 rows=1 width=8)
        Filter: (id > 0)";

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    (workspace, commands, cx)
}

/// Every command the consoles sent since the last call.
fn sent(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<QueryCommand> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::Query(command) => Some(command),
            Command::Browse(_) => None,
        })
        .collect()
}

/// Presses Explain and returns the one command it sent.
fn explain(commands: &mut Commands, cx: &mut VisualTestContext) -> (String, Reply) {
    click("explain", cx);
    let mut sent = sent(commands, cx);
    assert_eq!(sent.len(), 1);
    match sent.pop() {
        Some(QueryCommand::Explain {
            console: 1,
            sql,
            reply,
        }) => (sql, reply),
        _ => panic!("expected an explain of console 1"),
    }
}

fn answer(
    reply: Reply,
    plan: Result<&str, CoreError>,
    tx_state: TxState,
    cx: &mut VisualTestContext,
) {
    let report = PlanReport {
        plan: plan.map(str::to_owned),
        tx_state,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

fn console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ConsolePanel> {
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        editors.active_console().expect("a console is open").clone()
    })
}

fn output(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ConsoleOutput> {
    console(workspace, cx).read_with(cx, |console, _| console.output().clone())
}

/// The view on screen and the plan's text, if there is one.
fn showing(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (View, Option<String>) {
    output(workspace, cx).read_with(cx, |output, cx| {
        let text = output
            .plan()
            .map(|state| state.read(cx).value().to_string());
        (output.view(), text)
    })
}

fn set_script(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    let console = console(workspace, cx);
    let editor = console.read_with(cx, |console, _| console.editor().clone());
    let script = script.to_owned();
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| state.set_value(script, window, cx));
    });
}

#[gpui_kit::test]
fn the_plan_of_the_statement_at_the_caret_is_shown_unchanged(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    set_script(&workspace, "select 1;\nselect 2;", cx);
    click("toggle-output", cx);

    let (sql, reply) = explain(&mut commands, cx);
    assert_eq!(sql, "select 1");
    assert_eq!(shown(cx), [true, true, true]);
    answer(reply, Ok(PLAN), TxState::Idle, cx);

    assert_eq!(showing(&workspace, cx), (View::Plan, Some(PLAN.to_owned())));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(sent(&mut commands, cx).is_empty(), "nothing else is sent");

    let (_, reply) = explain(&mut commands, cx);
    answer(reply, Ok("Result"), TxState::Idle, cx);
    assert_eq!(showing(&workspace, cx), (View::Plan, Some("Result".into())));
}

#[gpui_kit::test]
fn a_failed_explain_is_logged_and_keeps_the_plan_closed(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    set_script(&workspace, "select * from nope", cx);
    let (_, reply) = explain(&mut commands, cx);
    let error = CoreError::UnexpectedResult("no such table".into());
    let message = error.to_string();

    answer(reply, Err(error), TxState::Idle, cx);

    assert_eq!(showing(&workspace, cx), (View::Messages, None));
    output(&workspace, cx).read_with(cx, |output, _| {
        let entries = output.log().entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].statement, "select * from nope");
        assert_eq!(entries[0].outcome, Outcome::Failed(message));
    });
}

#[gpui_kit::test]
fn explain_without_a_statement_sends_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    for script in ["", "  \n-- only a comment\n"] {
        set_script(&workspace, script, cx);
        click("explain", cx);
        assert!(sent(&mut commands, cx).is_empty(), "sent for {script:?}");
    }
}

#[gpui_kit::test]
fn the_console_learns_the_transaction_an_explain_left(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let (_, reply) = explain(&mut commands, cx);

    answer(reply, Ok(PLAN), TxState::InTransaction, cx);

    let state = console(&workspace, cx).read_with(cx, |console, _| console.tx_state());
    assert_eq!(state, TxState::InTransaction);
}

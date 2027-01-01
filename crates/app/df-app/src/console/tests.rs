//! The console's transaction controls and the close dialog, against the fake backend.

use std::time::UNIX_EPOCH;

use df_core::{CloseAnswer, CoreError, Isolation, ScriptRun, TxMode, TxState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::ConsolePanel;
use crate::backend::{Backend, Command, QueryCommand, RunReport, TxReport, TxRequest};
use crate::data_sources::tests::label as form_label;
use crate::explorer::tests::{dialog_open, label};
use crate::output::log::Outcome;
use crate::workspace::Workspace;
use crate::workspace::tests::{click, open_with, shown};

pub(super) type Commands = UnboundedReceiver<Command>;
type TxReply = oneshot::Sender<Result<TxReport, CoreError>>;

pub(super) fn open(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    (workspace, commands, cx)
}

/// The next command a console sent, if any, skipping the explorer's.
pub(super) fn sent(commands: &mut Commands, cx: &mut VisualTestContext) -> Option<QueryCommand> {
    cx.run_until_parked();
    std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Query(command) => Some(command),
        _ => None,
    })
}

fn request(commands: &mut Commands, cx: &mut VisualTestContext) -> (TxRequest, TxReply) {
    match sent(commands, cx) {
        Some(QueryCommand::Transaction { request, reply, .. }) => (request, reply),
        _ => panic!("expected a transaction request"),
    }
}

pub(super) fn press(id: &'static str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.run_until_parked();
}

/// Runs the console's statement and answers that it left the transaction in `state`.
fn run_leaving(state: TxState, commands: &mut Commands, cx: &mut VisualTestContext) {
    press("run", cx);
    let Some(QueryCommand::Run { reply, .. }) = sent(commands, cx) else {
        panic!("expected a run");
    };
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: Vec::new(),
            not_run: 0,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: state,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

fn answer(reply: TxReply, state: TxState, error: Option<&str>, cx: &mut VisualTestContext) {
    let report = TxReport {
        state,
        error: error.map(str::to_owned),
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

pub(super) fn console(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConsolePanel> {
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        editors.active_console().expect("a console is open").clone()
    })
}

/// The console's messages, as statement and outcome.
fn logged(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, Outcome)> {
    let output = console(workspace, cx).read_with(cx, |console, _| console.output().clone());
    output.read_with(cx, |output, _| {
        let entries = output.log().entries().iter();
        entries
            .map(|entry| (entry.statement.clone(), entry.outcome.clone()))
            .collect()
    })
}

fn line(statement: &str, outcome: Outcome) -> (String, Outcome) {
    (statement.to_owned(), outcome)
}

/// The labels of the badges on screen: the console's and the status bar's.
fn badges(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let badges = window.find_all("tx-badge");
        badges
            .iter()
            .filter_map(|badge| {
                // The time it started at is not known here.
                let (what, since) = badge.label()?.split_once(" · ")?;
                assert_eq!(since.len(), "00:00:00".len());
                Some(what.to_owned())
            })
            .collect()
    })
}

fn close_console(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", 1_u64), cx);
    });
    cx.run_until_parked();
}

fn consoles_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).active_console().is_some()
    })
}

#[gpui_kit::test]
fn the_toggle_changes_the_mode_unless_it_is_refused(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let panel = console(&workspace, cx);
    let mode = |cx: &mut VisualTestContext| panel.read_with(cx, |console, _| console.tx_mode());
    assert_eq!(mode(cx), TxMode::Auto);

    press("tx-mode", cx);
    press("tx-manual", cx);
    let (asked, reply) = request(&mut commands, cx);
    assert_eq!(asked, TxRequest::SetMode(TxMode::Manual));
    answer(reply, TxState::Idle, None, cx);
    assert_eq!(mode(cx), TxMode::Manual);
    assert!(logged(&workspace, cx).is_empty());

    run_leaving(TxState::InTransaction, &mut commands, cx);
    press("tx-mode", cx);
    press("tx-auto", cx);
    let (asked, reply) = request(&mut commands, cx);
    assert_eq!(asked, TxRequest::SetMode(TxMode::Auto));
    answer(reply, TxState::InTransaction, Some("still open"), cx);

    assert_eq!(mode(cx), TxMode::Manual);
    assert_eq!(
        logged(&workspace, cx),
        [line("auto commit", Outcome::Failed("still open".into()))]
    );
}

#[gpui_kit::test]
fn a_chosen_isolation_level_is_asked_again_of_the_next_session(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let panel = console(&workspace, cx);
    let level = TxRequest::SetIsolation(Isolation::Serializable);

    press("tx-mode", cx);
    press("Serializable", cx);
    let (asked, reply) = request(&mut commands, cx);
    assert_eq!(asked, level);
    answer(reply, TxState::Idle, None, cx);
    assert!(logged(&workspace, cx).is_empty());

    cx.update(|_, cx| panel.update(cx, |console, cx| console.session_ended(cx)));
    assert_eq!(request(&mut commands, cx).0, level);
}

#[gpui_kit::test]
fn commit_and_roll_back_act_only_on_an_open_transaction(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    for button in ["commit", "rollback"] {
        press(button, cx);
        assert!(sent(&mut commands, cx).is_none(), "{button} is enabled");
    }

    run_leaving(TxState::InTransaction, &mut commands, cx);
    press("toggle-output", cx);
    press("commit", cx);
    // Its line has to be seen.
    assert_eq!(shown(cx), [true, true, true]);
    let (asked, reply) = request(&mut commands, cx);
    assert_eq!(asked, TxRequest::Commit);
    answer(reply, TxState::Idle, None, cx);
    assert_eq!(logged(&workspace, cx), [line("commit", Outcome::Done)]);
    press("commit", cx);
    assert!(sent(&mut commands, cx).is_none());

    run_leaving(TxState::Failed, &mut commands, cx);
    press("commit", cx);
    assert!(sent(&mut commands, cx).is_none(), "commit of a failed one");
    press("rollback", cx);
    let (asked, reply) = request(&mut commands, cx);
    assert_eq!(asked, TxRequest::Rollback);
    answer(reply, TxState::Failed, Some("lost"), cx);
    assert_eq!(
        logged(&workspace, cx)[1],
        line("rollback", Outcome::Failed("lost".into()))
    );
}

#[gpui_kit::test]
fn the_badge_tells_an_open_transaction_from_a_failed_one(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    assert!(badges(cx).is_empty());

    run_leaving(TxState::InTransaction, &mut commands, cx);
    assert_eq!(badges(cx), ["In transaction", "In transaction"]);
    let mark = form_label(("tab-transaction", 1_u64), cx).expect("the tab has its mark");
    assert!(mark.starts_with("In transaction · "), "{mark}");
    run_leaving(TxState::Failed, &mut commands, cx);
    assert_eq!(badges(cx), ["Transaction failed", "Transaction failed"]);
    run_leaving(TxState::Idle, &mut commands, cx);
    assert!(badges(cx).is_empty());
    assert_eq!(form_label(("tab-transaction", 1_u64), cx), None);
}

#[gpui_kit::test]
fn closing_with_no_open_transaction_asks_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    close_console(cx);

    assert!(!dialog_open(cx));
    assert!(!consoles_open(&workspace, cx));
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Close(1))
    ));
}

#[gpui_kit::test]
fn commit_and_roll_back_in_the_dialog_end_the_transaction_then_close(cx: &mut TestAppContext) {
    for (button, expected) in [
        ("close-commit", CloseAnswer::Commit),
        ("close-rollback", CloseAnswer::Rollback),
    ] {
        let (workspace, mut commands, cx) = open(cx);
        run_leaving(TxState::InTransaction, &mut commands, cx);

        close_console(cx);
        assert_eq!(
            label("close-question", cx).as_deref(),
            Some("Open transaction on fixture")
        );
        assert!(sent(&mut commands, cx).is_none(), "closed before an answer");
        press(button, cx);
        let (asked, reply) = request(&mut commands, cx);
        assert_eq!(asked, TxRequest::Close(expected));
        assert!(consoles_open(&workspace, cx));
        answer(reply, TxState::Idle, None, cx);

        assert!(!dialog_open(cx));
        assert!(!consoles_open(&workspace, cx));
        assert!(matches!(
            sent(&mut commands, cx),
            Some(QueryCommand::Close(1))
        ));
    }
}

#[gpui_kit::test]
fn cancel_in_the_dialog_keeps_the_console(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run_leaving(TxState::InTransaction, &mut commands, cx);
    close_console(cx);

    press("close-cancel", cx);

    assert!(!dialog_open(cx));
    assert!(consoles_open(&workspace, cx));
    assert!(sent(&mut commands, cx).is_none());
    assert_eq!(badges(cx).len(), 2);
}

#[gpui_kit::test]
fn a_failed_commit_keeps_the_console_and_shows_why(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    run_leaving(TxState::InTransaction, &mut commands, cx);
    close_console(cx);
    press("close-commit", cx);
    let (_, reply) = request(&mut commands, cx);

    // The server rolled it back, so nothing is left to answer.
    answer(reply, TxState::Idle, Some("constraint violated"), cx);

    assert!(dialog_open(cx));
    assert_eq!(
        label("close-error", cx).as_deref(),
        Some("constraint violated")
    );
    press("close-commit", cx);
    press("close-rollback", cx);
    assert!(sent(&mut commands, cx).is_none());
    assert!(consoles_open(&workspace, cx));
    assert_eq!(
        logged(&workspace, cx),
        [line(
            "commit",
            Outcome::Failed("constraint violated".into())
        )]
    );
}

#[gpui_kit::test]
fn cancel_stops_the_run_the_answer_waits_for(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    run_leaving(TxState::InTransaction, &mut commands, cx);
    close_console(cx);
    press("close-rollback", cx);
    let (_, _reply) = request(&mut commands, cx);

    press("close-cancel", cx);

    assert!(dialog_open(cx));
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Stop(1))
    ));
}

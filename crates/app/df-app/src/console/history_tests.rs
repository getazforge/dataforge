//! What the query history keeps of the console's runs, against the fake backend.

use std::time::{Duration, UNIX_EPOCH};

use df_core::connection::SourceLabel;
use df_core::workspace::{HistoryEntry, HistoryOutcome};
use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::{Engine, ExecOutcome};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::tests::{Commands, console, open, press, sent};
use crate::backend::{QueryCommand, RunReport};
use crate::source_label;
use crate::workspace::Workspace;

/// Presses `button` and answers that these statements ran, and one was left unrun.
fn answer_run(
    button: &'static str,
    statements: Vec<StatementResult>,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    press(button, cx);
    let Some(QueryCommand::Run { reply, .. }) = sent(commands, cx) else {
        panic!("expected a run");
    };
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements,
            not_run: 1,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

fn result(sql: &str, outcome: Result<ExecOutcome, CoreError>) -> StatementResult {
    StatementResult {
        sql: sql.to_owned(),
        span: 0..sql.len(),
        line: 1,
        outcome,
        started_at: UNIX_EPOCH,
        elapsed: Duration::from_millis(3),
        notices: Vec::new(),
    }
}

fn recorded(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<HistoryEntry> {
    workspace.read_with(cx, |workspace, cx| {
        let history = workspace.editors().read(cx).history();
        history.read(cx).entries().to_vec()
    })
}

#[gpui_kit::test]
fn each_statement_of_a_run_is_recorded_once_failed_ones_included(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let panel = console(&workspace, cx);
    let source = panel.read_with(cx, |console, _| console.backend().source_name());
    let done = || {
        result(
            "delete from t",
            Ok(ExecOutcome::Command { rows_affected: 2 }),
        )
    };
    let failed = || result("select x", Err(CoreError::UnexpectedResult("boom".into())));
    let expected = [
        HistoryEntry::new(&source, Engine::Postgres, &done()),
        HistoryEntry::new(&source, Engine::Postgres, &failed()),
    ];

    // The script's third statement was not run, and is not recorded.
    answer_run("run-script", vec![done(), failed()], &mut commands, cx);

    assert_eq!(recorded(&workspace, cx), expected);
    assert_eq!(expected[1].outcome, HistoryOutcome::Failed);

    // Run records as Run script does.
    answer_run("run", vec![done()], &mut commands, cx);
    assert_eq!(recorded(&workspace, cx)[2..], [expected[0].clone()]);
}

#[gpui_kit::test]
fn a_source_without_a_history_records_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let panel = console(&workspace, cx);
    let source = panel.read_with(cx, |console, _| console.backend().source_name());
    let label = SourceLabel {
        no_history: true,
        ..SourceLabel::default()
    };
    cx.update(|_, cx| source_label::set(&source, label, cx));

    let done = result(
        "delete from t",
        Ok(ExecOutcome::Command { rows_affected: 2 }),
    );
    answer_run("run", vec![done], &mut commands, cx);

    assert!(recorded(&workspace, cx).is_empty());
}

#[gpui_kit::test]
fn a_run_refused_before_any_statement_records_nothing(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);

    press("run", cx);
    let Some(QueryCommand::Run { reply, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };
    let refused = CoreError::UnexpectedResult("no connection".into());
    assert!(reply.send(Err(refused)).is_ok(), "the console still waits");
    cx.run_until_parked();

    assert!(recorded(&workspace, cx).is_empty());
}

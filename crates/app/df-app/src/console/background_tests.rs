//! Runs that end out of sight, the running tasks, and writes to production.

use std::time::{Duration, UNIX_EPOCH};

use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::{DriverError, ErrorKind, ExecOutcome};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::tests::sent;
use crate::backend::{Backend, Command, QueryCommand, RunReport};
use crate::data_sources::tests::{click, label, shows};
use crate::notifications;
use crate::workspace::event_tests::{PRODUCTION, act_on_last, label_source};
use crate::workspace::tests::{open_with, write};

type Commands = tokio::sync::mpsc::UnboundedReceiver<Command>;

fn finish(
    outcome: Result<ExecOutcome, CoreError>,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    let Some(QueryCommand::Run { sql, reply, .. }) = sent(commands, cx) else {
        panic!("expected a run");
    };
    let result = StatementResult {
        span: 0..sql.len(),
        sql,
        line: 1,
        outcome,
        started_at: UNIX_EPOCH,
        elapsed: Duration::from_millis(12),
        notices: Vec::new(),
    };
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements: vec![result],
            not_run: 0,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

fn notices(cx: &mut VisualTestContext) -> Vec<(String, String)> {
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        notices
            .map(|notice| {
                let detail = notice.detail.clone().unwrap_or_default();
                (notice.title.to_string(), detail.to_string())
            })
            .collect()
    })
}

const DONE: Result<ExecOutcome, CoreError> = Ok(ExecOutcome::Command { rows_affected: 3 });

#[gpui_kit::test]
fn a_run_behind_another_tab_says_when_it_ends(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    click("run", cx);
    click("new-console", cx);

    finish(DONE, &mut commands, cx);

    let expected = (
        "Console 1 finished".to_owned(),
        "3 rows affected · 12 ms".to_owned(),
    );
    assert_eq!(notices(cx), [expected]);
    act_on_last(cx);
    let active = workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        editors
            .active_console()
            .map(|console| console.read(cx).name())
    });
    assert_eq!(active.as_deref(), Some("Console 1"));
}

#[gpui_kit::test]
fn a_run_in_sight_or_stopped_says_nothing(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);
    click("run", cx);
    finish(DONE, &mut commands, cx);

    click("run", cx);
    click("new-console", cx);
    let cancelled = DriverError::new(ErrorKind::Cancelled, "cancelled");
    finish(Err(CoreError::Driver(cancelled)), &mut commands, cx);

    assert!(notices(cx).is_empty());
}

#[gpui_kit::test]
fn a_running_statement_is_listed_until_it_ends(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (_, cx) = open_with(backend, cx);
    assert!(!shows("running-tasks", cx));
    click("run", cx);
    let Some(QueryCommand::Run { reply, .. }) = sent(&mut commands, cx) else {
        panic!("expected a run");
    };

    assert_eq!(
        label("running-tasks", cx).as_deref(),
        Some("Console 1: select 1")
    );
    assert_eq!(label("running-time", cx), None);
    cx.executor().advance_clock(Duration::from_secs(1));
    assert_eq!(label("running-time", cx).as_deref(), Some("1 s"));
    click("running-tasks", cx);
    click(("stop-task", 0_usize), cx);
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Stop(1))
    ));

    drop(reply);
    assert!(!shows("running-tasks", cx));
}

#[gpui_kit::test]
fn a_write_to_production_is_asked_about_first(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    label_source(PRODUCTION, cx);

    click("run", cx);
    assert!(sent(&mut commands, cx).is_some(), "a read just runs");

    write(&workspace, "delete from orders", cx);
    click("run", cx);
    assert!(sent(&mut commands, cx).is_none());
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("delete from orders")
    );
    click("production-cancel", cx);
    assert!(sent(&mut commands, cx).is_none());

    click("run", cx);
    click("production-run", cx);
    assert!(matches!(
        sent(&mut commands, cx),
        Some(QueryCommand::Run { sql, .. }) if sql == "delete from orders"
    ));
}

use std::time::{Duration, UNIX_EPOCH};

use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::{ExecOutcome, RowSet};
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::{ConsoleOutput, View};
use crate::backend::{Backend, Command, QueryCommand, RunReport};
use crate::workspace::Workspace;
use crate::workspace::tests::{SCRIPT, click, open_with, shown, write};

pub(crate) type Commands = UnboundedReceiver<Command>;
pub(crate) type Reply = oneshot::Sender<Result<RunReport, CoreError>>;

pub(crate) fn open(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (backend, commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    (workspace, commands, cx)
}

/// The next command a console sent, skipping the explorer's.
fn query(commands: &mut Commands) -> QueryCommand {
    loop {
        let command = commands.try_recv().expect("a console sent a command");
        if let Command::Query(command) = command {
            return command;
        }
    }
}

pub(crate) fn run_request(commands: &mut Commands) -> (u64, String, Reply) {
    match query(commands) {
        QueryCommand::Run {
            console,
            sql,
            reply,
            ..
        } => (console, sql, reply),
        _ => panic!("expected a run"),
    }
}

pub(crate) fn statement(sql: &str, outcome: Result<ExecOutcome, CoreError>) -> StatementResult {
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

pub(crate) fn rows(sql: &str) -> StatementResult {
    let set = RowSet {
        rows: vec![vec![Some("1".into())]],
        ..RowSet::default()
    };
    statement(sql, Ok(ExecOutcome::Rows(set)))
}

pub(crate) fn answer(reply: Reply, statements: Vec<StatementResult>, not_run: usize) {
    let report = RunReport {
        started: UNIX_EPOCH,
        run: ScriptRun {
            statements,
            not_run,
            transaction: None,
            stored_by_chain: 0,
        },
        tx_state: TxState::Idle,
    };
    reply.send(Ok(report)).expect("the console still waits");
}

/// The output on screen in the dock.
pub(crate) fn on_screen(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ConsoleOutput> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let panel = workspace.output().read(cx);
        panel.console().expect("a console shows").clone()
    })
}

fn statements(output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext) -> Vec<String> {
    output.read_with(cx, |output, _| {
        let entries = output.log().entries();
        entries.iter().map(|e| e.statement.clone()).collect()
    })
}

pub(crate) fn titles(output: &Entity<ConsoleOutput>, cx: &mut VisualTestContext) -> Vec<String> {
    output.read_with(cx, |output, _| {
        let tabs = output.results().tabs();
        tabs.iter().map(|tab| tab.title.clone()).collect()
    })
}

/// Clicks a console's tab on its name, just left of the close button.
fn click_console_tab(number: u64, cx: &mut VisualTestContext) {
    let close_button = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("close-console", number)).bounds()
    });
    let name = point(close_button.left() - px(12.), close_button.center().y);
    cx.simulate_click(name, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn each_console_keeps_its_output_and_the_dock_follows_focus(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click("run", cx);
    cx.run_until_parked();
    let (console, _, reply) = run_request(&mut commands);
    assert_eq!(console, 1);
    answer(reply, vec![rows("select 1")], 0);
    let first = on_screen(&workspace, cx);

    click("new-console", cx);
    let second = on_screen(&workspace, cx);
    assert_ne!(first, second);
    write(&workspace, "select 2;", cx);
    assert!(statements(&second, cx).is_empty());
    click("run", cx);
    cx.run_until_parked();
    let (console, _, reply) = run_request(&mut commands);
    assert_eq!(console, 2);
    answer(reply, vec![rows("select 2")], 0);

    assert_eq!(on_screen(&workspace, cx), second);
    assert_eq!(statements(&second, cx), ["select 2"]);
    click_console_tab(1, cx);
    assert_eq!(on_screen(&workspace, cx), first);
    assert_eq!(statements(&first, cx), ["select 1"]);
}

#[gpui_kit::test]
fn run_script_sends_the_whole_text_and_logs_each_statement(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click("run-script", cx);
    cx.run_until_parked();
    let (_, sql, reply) = run_request(&mut commands);
    assert_eq!(sql, SCRIPT);

    let mut block = statement(
        "do $$ begin raise notice 'cf notice'; end $$",
        Ok(ExecOutcome::Command { rows_affected: 0 }),
    );
    block.notices = vec!["cf notice".into()];
    answer(
        reply,
        vec![rows("select 1 as a"), block, rows("select 2 as b")],
        0,
    );

    let output = on_screen(&workspace, cx);
    output.read_with(cx, |output, _| {
        let entries = output.log().entries();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.elapsed.is_some()));
        assert_eq!(entries[1].notices, ["cf notice"]);
        // The last result is on screen.
        assert_eq!(output.view(), View::Result(1));
    });
    assert_eq!(titles(&output, cx), ["Result", "Result 2"]);

    output.update(cx, |output, cx| output.select(View::Messages, cx));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find(("log-entry", 2_usize)).visible());
    });
}

#[gpui_kit::test]
fn a_failed_statement_shows_its_error_and_the_messages(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click("run-script", cx);
    cx.run_until_parked();
    let (_, _, reply) = run_request(&mut commands);
    let error = CoreError::UnexpectedResult("no such table".into());
    let message = error.to_string();

    answer(
        reply,
        vec![
            rows("select 1"),
            statement("select * from nope", Err(error)),
        ],
        1,
    );

    let output = on_screen(&workspace, cx);
    output.read_with(cx, |output, _| {
        assert_eq!(output.view(), View::Messages);
        let failed = &output.log().entries()[1];
        assert_eq!(failed.outcome, super::log::Outcome::Failed(message));
        assert_eq!(
            failed.summary.as_deref(),
            Some("3 statements: 1 succeeded, 1 failed, 1 not run")
        );
    });
    // The rows read before the failure keep their tab.
    assert_eq!(titles(&output, cx), ["Result"]);
}

#[gpui_kit::test]
fn stop_and_close_act_on_their_console(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    click("new-console", cx);
    let output = on_screen(&workspace, cx).downgrade();

    click("stop", cx);
    write(&workspace, "select 1", cx);
    click("run", cx);
    // Stop did nothing while nothing ran.
    let QueryCommand::Run { reply, .. } = query(&mut commands) else {
        panic!("expected the run");
    };
    click("stop", cx);
    assert!(matches!(query(&mut commands), QueryCommand::Stop(2)));
    drop(reply);
    cx.run_until_parked();
    click("stop", cx);

    click_close(2, cx);
    assert!(matches!(query(&mut commands), QueryCommand::Close(2)));
    assert_ne!(on_screen(&workspace, cx).entity_id(), output.entity_id());
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
    assert!(output.upgrade().is_none(), "the closed output is kept");

    click_close(1, cx);
    workspace.read_with(cx, |workspace, cx| {
        assert!(workspace.output().read(cx).console().is_none());
    });
}

fn click_close(number: u64, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("close-console", number), cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_console_closed_after_a_restore_is_dropped(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    click("new-console", cx);
    let output = on_screen(&workspace, cx).downgrade();
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            let layout = workspace.layout(cx);
            workspace
                .restore(layout, window, cx)
                .expect("the layout loads");
        });
    });

    click_close(2, cx);
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();

    assert!(output.upgrade().is_none(), "the closed output is kept");
}

#[gpui_kit::test]
fn run_opens_a_closed_output_dock(cx: &mut TestAppContext) {
    for button in ["run", "run-script"] {
        let (_, _commands, cx) = open(cx);
        click("toggle-output", cx);
        assert_eq!(shown(cx), [true, true, false]);

        click(button, cx);

        assert_eq!(shown(cx), [true, true, true]);
    }
}

#[gpui_kit::test]
fn an_opened_table_stays_until_a_run_or_another_console(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    let panel = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    let table_shows = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| panel.table_selected())
    };
    let open_table = |cx: &mut VisualTestContext| {
        panel.update(cx, |panel, cx| {
            panel.open_table(Backend::disconnected(), "sales", "orders", cx)
        });
    };

    open_table(cx);
    assert!(table_shows(cx));
    click("run", cx);
    assert!(!table_shows(cx));
    open_table(cx);
    click("new-console", cx);
    assert!(!table_shows(cx));
    workspace.read_with(cx, |workspace, cx| {
        let area = workspace.dock_area().read(cx);
        assert!(area.is_dock_open(DockPlacement::Bottom));
    });

    click_close(1, cx);
    click_close(2, cx);
    assert!(table_shows(cx));
}

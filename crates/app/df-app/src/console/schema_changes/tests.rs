use std::time::{Duration, UNIX_EPOCH};

use df_core::{CoreError, ScriptRun, StatementResult, TxState};
use df_driver_api::ExecOutcome;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::backend::{BrowseCommand, Command, QueryCommand, RunReport, TxReport};
use crate::data_sources::tests::shows;
use crate::explorer::tests::{SEP, click, objects, open_listing, table_id};
use crate::workspace::Workspace;
use crate::workspace::tests::write;

type Commands = UnboundedReceiver<Command>;

/// The window with the schema `s` listed and its table `t` selected.
fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, Commands, &mut VisualTestContext) {
    let (workspace, commands, cx) = open_listing(objects(), cx);
    click(table_id(), cx);
    (workspace, commands, cx)
}

/// Runs `sql`, answered as done, or as failed, with the transaction left in `state`.
fn run(
    workspace: &Entity<Workspace>,
    sql: &str,
    done: bool,
    state: TxState,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) {
    write(workspace, sql, cx);
    while commands.try_recv().is_ok() {}
    click("run".into(), cx);
    // A drop is asked about first.
    if shows("production-run", cx) {
        click("production-run".into(), cx);
    }
    let reply = loop {
        let command = commands.try_recv().expect("a run");
        if let Command::Query(QueryCommand::Run { reply, .. }) = command {
            break reply;
        }
    };
    let outcome = if done {
        Ok(ExecOutcome::Command { rows_affected: 0 })
    } else {
        Err(CoreError::SchemaSwitchInTransaction)
    };
    let result = StatementResult {
        sql: sql.to_owned(),
        span: 0..sql.len(),
        line: 1,
        outcome,
        started_at: UNIX_EPOCH,
        elapsed: Duration::ZERO,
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
        tx_state: state,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

/// The schemas the explorer asked for again, answered as they were.
fn listed_again(commands: &mut Commands, cx: &mut VisualTestContext) -> Vec<String> {
    let schemas = std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::Browse(BrowseCommand::Schema(schema, reply)) => {
                reply.send(Ok(objects())).expect("the explorer waits");
                Some(schema)
            }
            _ => None,
        })
        .collect();
    cx.run_until_parked();
    schemas
}

#[gpui_kit::test]
fn a_table_created_in_the_console_shows_up_in_the_explorer(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let sql = "create table s.added (id int)";

    run(&workspace, sql, true, TxState::Idle, &mut commands, cx);

    let reply = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            Command::Browse(BrowseCommand::Schema(schema, reply)) if schema == "s" => Some(reply),
            _ => None,
        })
        .expect("the schema is listed again");
    let mut now = objects();
    let mut added = now.tables[0].clone();
    added.name = "added".to_owned();
    now.tables.insert(0, added);
    reply.send(Ok(now)).expect("the explorer waits");
    cx.run_until_parked();
    let selected = workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        explorer.selected_node(cx).map(|node| node.name.clone())
    });
    assert_eq!(selected.as_deref(), Some("t"));
    // Its folder is still open, and holds the new table too.
    let added = SharedString::from(format!("0{SEP}t{SEP}s{SEP}added"));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(added).is_some());
    });
}

#[gpui_kit::test]
fn only_what_a_statement_changed_is_listed(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    for (sql, done, schemas) in [
        ("DROP TABLE S.t", true, vec!["s"]),
        // Where the session looks it up is not known.
        ("alter table t add x int", true, vec!["s"]),
        ("create table other.t (id int)", true, vec![]),
        ("drop table s.t", false, vec![]),
        ("select * from s.t", true, vec![]),
    ] {
        run(&workspace, sql, done, TxState::Idle, &mut commands, cx);
        assert_eq!(listed_again(&mut commands, cx), schemas, "{sql}");
    }
}

#[gpui_kit::test]
fn a_change_in_a_transaction_waits_for_its_end(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let sql = "drop table s.t";

    run(
        &workspace,
        sql,
        true,
        TxState::InTransaction,
        &mut commands,
        cx,
    );
    assert_eq!(listed_again(&mut commands, cx), [""; 0]);

    click("commit".into(), cx);
    let reply = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            Command::Query(QueryCommand::Transaction { reply, .. }) => Some(reply),
            _ => None,
        })
        .expect("a commit");
    let report = TxReport {
        state: TxState::Idle,
        error: None,
    };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
    assert_eq!(listed_again(&mut commands, cx), ["s"]);
}

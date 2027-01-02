//! Explain, from the console's button to its output, against the fake backend.

use df_core::plan::{Plan, PlanNode};
use df_core::{CoreError, TxState};
use df_driver_api::Engine;
use gpui_kit::component::table::TableDelegate;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::PlanMode;
use crate::backend::{Backend, Command, PlanReport, QueryCommand};
use crate::console::ConsolePanel;
use crate::data_sources::tests::{label, shows};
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
            _ => None,
        })
        .collect()
}

/// Presses Explain and returns the one command it sent.
fn explain(commands: &mut Commands, cx: &mut VisualTestContext) -> (String, Reply) {
    click("explain", cx);
    explained(false, commands, cx)
}

/// The one command sent, an explain that runs its statement only if `analyzed`.
fn explained(
    analyzed: bool,
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> (String, Reply) {
    let mut sent = sent(commands, cx);
    assert_eq!(sent.len(), 1);
    match sent.pop() {
        Some(QueryCommand::Explain {
            console: 1,
            sql,
            analyze,
            reply,
        }) if analyze == analyzed => (sql, reply),
        _ => panic!("expected an explain of console 1"),
    }
}

/// A sort over a scan, as `plan_tree` reads it.
fn tree() -> PlanNode {
    PlanNode {
        node_type: "Sort".into(),
        sort_keys: vec!["id".into()],
        children: vec![PlanNode {
            node_type: "Seq Scan".into(),
            relation: Some("orders".into()),
            extra: vec![("Filter".into(), "(id > 0)".into())],
            ..PlanNode::default()
        }],
        ..PlanNode::default()
    }
}

/// Answers with the plan's text and its tree, or with why there is no plan.
fn answer(
    reply: Reply,
    plan: Result<&str, CoreError>,
    tx_state: TxState,
    cx: &mut VisualTestContext,
) {
    let plan = plan.map(|text| Plan {
        text: text.to_owned(),
        tree: Ok(tree()),
    });
    send(reply, plan, tx_state, cx);
}

fn send(
    reply: Reply,
    plan: Result<Plan, CoreError>,
    tx_state: TxState,
    cx: &mut VisualTestContext,
) {
    let report = PlanReport { plan, tx_state };
    reply.send(Ok(report)).expect("the console still waits");
    cx.run_until_parked();
}

/// Draws the window and returns the accessible labels of the properties on screen.
fn properties(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        (0..3usize)
            .filter_map(|ix| window.try_find(("plan-property", ix)))
            .filter_map(|element| element.label().map(str::to_owned))
            .collect()
    })
}

fn on_screen(id: (&'static str, usize), cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn press(id: (&'static str, usize), cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
}

fn mode(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PlanMode> {
    output(workspace, cx).read_with(cx, |output, cx| {
        output.plan().map(|plan| plan.read(cx).mode())
    })
}

/// How many columns the plan's tree has.
fn columns(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    output(workspace, cx).read_with(cx, |output, cx| {
        let plan = output.plan().expect("a plan is shown").read(cx);
        let tree = plan.tree.as_ref().expect("it has a tree");
        tree.table.read(cx).delegate().columns_count(cx)
    })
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
            .map(|plan| plan.read(cx).text().read(cx).value().to_string());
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

#[gpui_kit::test]
fn a_plan_opens_as_a_tree_and_the_switch_shows_its_text(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let (_, reply) = explain(&mut commands, cx);
    answer(reply, Ok(PLAN), TxState::Idle, cx);

    assert_eq!(mode(&workspace, cx), Some(PlanMode::Tree));
    // The root is selected.
    assert_eq!(properties(cx), ["Sort Key: id"]);

    click("plan-text", cx);
    assert_eq!(mode(&workspace, cx), Some(PlanMode::Text));
    assert!(properties(cx).is_empty());
    click("plan-tree", cx);
    assert_eq!(mode(&workspace, cx), Some(PlanMode::Tree));
    assert_eq!(properties(cx), ["Sort Key: id"]);

    // A new plan opens as a tree whatever the last one showed.
    click("plan-text", cx);
    let (_, reply) = explain(&mut commands, cx);
    answer(reply, Ok(PLAN), TxState::Idle, cx);
    assert_eq!(mode(&workspace, cx), Some(PlanMode::Tree));
}

#[gpui_kit::test]
fn the_properties_follow_the_selected_row_and_the_chevron_collapses(cx: &mut TestAppContext) {
    let (_, mut commands, cx) = open(cx);
    let (_, reply) = explain(&mut commands, cx);
    answer(reply, Ok(PLAN), TxState::Idle, cx);

    press(("row", 1usize), cx);
    assert_eq!(properties(cx), ["Filter: (id > 0)"]);

    // The click also selects the collapsed row.
    press(("plan-toggle", 0usize), cx);
    assert!(!on_screen(("row", 1usize), cx));
    assert_eq!(properties(cx), ["Sort Key: id"]);
    press(("plan-toggle", 0usize), cx);
    assert!(on_screen(("row", 1usize), cx));
}

#[gpui_kit::test]
fn a_plan_without_a_tree_keeps_its_text_and_logs_why(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    set_script(&workspace, "select 1", cx);
    let (_, reply) = explain(&mut commands, cx);
    let error = CoreError::UnsupportedPlanTree(Engine::MySql);
    let message = error.to_string();
    let plan = Plan {
        text: PLAN.into(),
        tree: Err(error),
    };

    send(reply, Ok(plan), TxState::Idle, cx);

    assert_eq!(showing(&workspace, cx), (View::Plan, Some(PLAN.to_owned())));
    assert_eq!(mode(&workspace, cx), Some(PlanMode::Text));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("plan-tree").is_none(), "there is no switch");
    });
    output(&workspace, cx).read_with(cx, |output, _| {
        let entries = output.log().entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].statement, "select 1");
        assert_eq!(entries[0].outcome, Outcome::Failed(message));
    });
}

#[gpui_kit::test]
fn analyzing_a_read_runs_it_unasked_and_shows_the_real_figures(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    set_script(&workspace, "select 1;\nselect 2;", cx);

    click("explain-analyzed", cx);
    let (sql, reply) = explained(true, &mut commands, cx);
    assert_eq!(sql, "select 1");
    let mut root = tree();
    root.actual_rows = Some(7.0);
    let plan = Plan {
        text: "[]".into(),
        tree: Ok(root),
    };
    send(reply, Ok(plan), TxState::Idle, cx);

    assert_eq!(mode(&workspace, cx), Some(PlanMode::Tree));
    assert_eq!(columns(&workspace, cx), 8);

    let (_, reply) = explain(&mut commands, cx);
    answer(reply, Ok(PLAN), TxState::Idle, cx);
    assert_eq!(
        columns(&workspace, cx),
        5,
        "an estimate has no real figures"
    );
}

#[gpui_kit::test]
fn analyzing_a_write_asks_first_on_any_source(cx: &mut TestAppContext) {
    const WRITE: &str = "update person set a = 1 where id = 1";
    let (workspace, mut commands, cx) = open(cx);
    set_script(&workspace, WRITE, cx);

    click("explain-analyzed", cx);
    assert!(sent(&mut commands, cx).is_empty(), "nothing runs unasked");
    assert_eq!(label("production-statement", cx).as_deref(), Some(WRITE));
    click("production-cancel", cx);
    assert!(!shows("production-run", cx));
    assert!(sent(&mut commands, cx).is_empty(), "Cancel sends nothing");

    click("explain-analyzed", cx);
    click("production-run", cx);
    let (sql, _reply) = explained(true, &mut commands, cx);
    assert_eq!(sql, WRITE);
}

#[gpui_kit::test]
fn only_an_engine_that_can_analyze_offers_it(cx: &mut TestAppContext) {
    for (engine, offered) in [
        (Engine::MySql, true),
        (Engine::MariaDb, true),
        (Engine::SqlServer, false),
        (Engine::Sqlite, false),
    ] {
        let (backend, _commands) = Backend::fake_on(engine);
        let (_, cx) = open_with(backend, cx);
        assert!(shows("explain", cx), "{engine}");
        assert_eq!(shows("explain-analyzed", cx), offered, "{engine}");
    }
}

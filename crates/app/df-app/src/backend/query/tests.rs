//! The console's task, on sessions of a SQLite file: real transactions, in process.

use std::fs;
use std::path::{Path, PathBuf};

use df_core::{ConnectionProfile, open_session};
use df_driver_api::{Engine, ExecOutcome, SslMode};
use forge_secrets::MemoryStore;
use tokio::sync::oneshot;

use super::*;
use crate::backend::tests::container;

/// An empty database file of the test's own.
fn database(name: &str) -> PathBuf {
    // Next to the test binary, on disk; unit tests get no `CARGO_TARGET_TMPDIR`.
    let binary = std::env::current_exe().expect("the test binary has a path");
    let dir = binary.parent().expect("it is in a directory");
    let file = dir.join(format!("query-{name}-{}.db", std::process::id()));
    fs::write(&file, []).expect("the build output is writable");
    file
}

async fn tab_on(file: &Path) -> QueryTab {
    let mut profile: ConnectionProfile = container(Engine::Postgres, 55432).saved.profile;
    profile.password = None;
    profile.config.engine = Engine::Sqlite;
    profile.config.database = file.display().to_string();
    profile.config.user = None;
    profile.config.ssl_mode = SslMode::Disable;
    let session = open_session(&profile, &MemoryStore::default())
        .await
        .expect("SQLite opens the file");
    QueryTab::new(session, &profile.config, TxMode::Auto)
}

async fn count(tab: &mut QueryTab) -> String {
    let result = tab
        .run_statement("select count(*) from t", &Default::default())
        .await;
    match result.outcome {
        Ok(ExecOutcome::Rows(set)) => set.rows[0][0].clone().unwrap_or_default(),
        other => panic!("{other:?}"),
    }
}

/// A console's task, to queue requests on before or while it runs.
struct Console(mpsc::UnboundedSender<Request>);

impl Console {
    fn start(tab: Option<QueryTab>) -> Self {
        let (requests, received) = mpsc::unbounded_channel();
        let core = Arc::new(Core::new(container(Engine::Postgres, 55432)));
        tokio::spawn(work(
            core,
            1,
            CancellerSlot::default(),
            Default::default(),
            received,
            tab,
        ));
        Self(requests)
    }

    fn run(&self, sql: &str) -> oneshot::Receiver<Result<RunReport, CoreError>> {
        let (reply, answer) = oneshot::channel();
        assert!(
            self.0
                .send(Request::Run(sql.into(), ParamValues::new(), reply))
                .is_ok()
        );
        answer
    }

    fn explain(&self, sql: &str) -> oneshot::Receiver<Result<PlanReport, CoreError>> {
        let (reply, answer) = oneshot::channel();
        assert!(
            self.0
                .send(Request::Explain(sql.into(), false, reply))
                .is_ok()
        );
        answer
    }

    fn transaction(&self, request: TxRequest) -> oneshot::Receiver<Result<TxReport, CoreError>> {
        let (reply, answer) = oneshot::channel();
        assert!(self.0.send(Request::Transaction(request, reply)).is_ok());
        answer
    }
}

async fn ran(answer: oneshot::Receiver<Result<RunReport, CoreError>>) -> TxState {
    let report = answer.await.expect("answered").expect("the run has a tab");
    report.tx_state
}

async fn done(answer: oneshot::Receiver<Result<TxReport, CoreError>>) -> (TxState, bool) {
    let report = answer.await.expect("answered").expect("always a report");
    (report.state, report.error.is_none())
}

#[tokio::test]
async fn mode_changes_commit_and_rollback_keep_their_place_among_the_runs() {
    let file = database("order");
    let mut other = tab_on(&file).await;
    other
        .run_statement("create table t (n int)", &Default::default())
        .await;
    let console = Console::start(Some(tab_on(&file).await));

    // All queued at once: each must see what the ones before it did.
    let auto = console.run("insert into t values (0)");
    let manual = console.transaction(TxRequest::SetMode(TxMode::Manual));
    let first = console.run("insert into t values (1)");
    let refused = console.transaction(TxRequest::SetMode(TxMode::Auto));

    assert_eq!(ran(auto).await, TxState::Idle);
    assert_eq!(done(manual).await, (TxState::Idle, true));
    assert_eq!(ran(first).await, TxState::InTransaction);
    assert_eq!(done(refused).await, (TxState::InTransaction, false));
    assert_eq!(count(&mut other).await, "1");

    let commit = console.transaction(TxRequest::Commit);
    let second = console.run("insert into t values (2)");
    assert_eq!(done(commit).await, (TxState::Idle, true));
    // The refused switch left the console in manual mode.
    assert_eq!(ran(second).await, TxState::InTransaction);
    assert_eq!(count(&mut other).await, "2");

    let rollback = console.transaction(TxRequest::Rollback);
    let auto = console.transaction(TxRequest::SetMode(TxMode::Auto));
    let third = console.run("insert into t values (3)");
    assert_eq!(done(rollback).await, (TxState::Idle, true));
    assert_eq!(done(auto).await, (TxState::Idle, true));
    assert_eq!(ran(third).await, TxState::Idle);
    assert_eq!(count(&mut other).await, "3");
}

#[tokio::test]
async fn a_mode_chosen_before_the_first_run_connects_nothing() {
    let console = Console::start(None);

    let manual = console.transaction(TxRequest::SetMode(TxMode::Manual));
    let commit = console.transaction(TxRequest::Commit);

    assert_eq!(done(manual).await, (TxState::Idle, true));
    assert_eq!(done(commit).await, (TxState::Idle, true));
}

#[tokio::test]
async fn a_failed_statement_leaves_the_transaction_to_commit() {
    let file = database("failed");
    let mut other = tab_on(&file).await;
    other
        .run_statement("create table t (n int primary key)", &Default::default())
        .await;
    let console = Console::start(Some(tab_on(&file).await));
    drop(console.transaction(TxRequest::SetMode(TxMode::Manual)));

    drop(console.run("insert into t values (1)"));
    let failed = console.run("insert into t values (1)");
    let commit = console.transaction(TxRequest::Commit);

    assert_eq!(ran(failed).await, TxState::InTransaction);
    assert_eq!(done(commit).await, (TxState::Idle, true));
    assert_eq!(count(&mut other).await, "1");

    // One that takes the transaction with it leaves nothing to commit.
    drop(console.run("insert into t values (2)"));
    let lost = console.run("insert or rollback into t values (1)");
    assert_eq!(ran(lost).await, TxState::Idle);
    assert_eq!(count(&mut other).await, "1");
}

#[tokio::test]
async fn a_failed_commit_leaves_the_console_in_its_transaction() {
    let file = database("deferred");
    let mut other = tab_on(&file).await;
    other
        .run_statement("create table t (n int primary key)", &Default::default())
        .await;
    let console = Console::start(Some(tab_on(&file).await));
    let setup = console.run(
        "pragma foreign_keys = on; \
         create table c (n int references t deferrable initially deferred)",
    );
    drop(console.transaction(TxRequest::SetMode(TxMode::Manual)));
    drop(console.run("insert into c values (1)"));

    let commit = console.transaction(TxRequest::Commit);
    let next = console.run("insert into t values (9)");

    ran(setup).await;
    // SQLite keeps the transaction, for the data to be fixed.
    assert_eq!(done(commit).await, (TxState::InTransaction, false));
    assert_eq!(ran(next).await, TxState::InTransaction);
    assert_eq!(count(&mut other).await, "0");

    // The same when the commit is a statement of a run.
    drop(console.transaction(TxRequest::Rollback));
    drop(console.run("insert into c values (1)"));
    let typed = console.run("commit");
    let next = console.run("insert into t values (9)");

    assert_eq!(ran(typed).await, TxState::InTransaction);
    assert_eq!(ran(next).await, TxState::InTransaction);
    assert_eq!(count(&mut other).await, "0");
}

#[tokio::test]
async fn an_explain_runs_in_the_console_transaction() {
    let file = database("explain");
    let console = Console::start(Some(tab_on(&file).await));
    drop(console.transaction(TxRequest::SetMode(TxMode::Manual)));

    // `explain (...)` is PostgreSQL's: SQLite refuses it, and keeps the transaction
    // the explain opened on the console's session.
    let explained = console.explain("select 1");
    let commit = console.transaction(TxRequest::Commit);

    let report = explained.await.expect("answered").expect("there is a tab");
    assert!(report.plan.is_err());
    assert_eq!(report.tx_state, TxState::InTransaction);
    assert_eq!(done(commit).await, (TxState::Idle, true));
}

/// A live check against the PostgreSQL container: a join that reaches one side by its
/// index. Run it with `cargo test -p df-app -- --ignored`.
#[tokio::test]
#[ignore = "needs the dfaudit-pg-a container"]
async fn a_live_explain_brings_the_text_and_the_tree() {
    const JOIN: &str = "select * from sales.orders o \
                        join sales.order_items i on i.order_id = o.id where o.id = 1";
    let core = Core::new(container(Engine::Postgres, 55432));
    let mut slot = None;
    let canceller = CancellerSlot::default();

    let report = explain(
        &core,
        1,
        &mut slot,
        TxSettings::default(),
        &canceller,
        JOIN,
        false,
    )
    .await;
    let plan = report.expect("it connects").plan.expect("a plan");
    let tree = plan.tree.expect("a tree");
    println!("{}\n{tree:#?}", plan.text);
    assert!(plan.text.contains("Index"), "{}", plan.text);
    assert!(!tree.children.is_empty());
}

/// MySQL gives its own text and no tree yet.
#[tokio::test]
#[ignore = "needs the dfaudit-mysql container"]
async fn a_live_mysql_explain_brings_the_text_without_a_tree() {
    const JOIN: &str = "select * from customers c \
                        join orders o on o.customer_id = c.id where c.id = 1";
    let core = Core::new(container(Engine::MySql, 53306));
    let mut slot = None;
    let canceller = CancellerSlot::default();

    let report = explain(
        &core,
        1,
        &mut slot,
        TxSettings::default(),
        &canceller,
        JOIN,
        false,
    )
    .await;
    let plan = report.expect("it connects").plan.expect("a plan");
    println!("{}", plan.text);
    assert!(plan.text.contains("fk_ord_cust"), "{}", plan.text);
    assert_eq!(
        plan.tree.expect("a tree").index.as_deref(),
        Some("fk_ord_cust")
    );
}

#[tokio::test]
async fn closing_a_console_drops_its_session_and_its_pending_run() {
    let core = Arc::new(Core::new(container(Engine::Postgres, 55432)));
    let mut sessions = QuerySessions::new(core);
    let (reply, answer) = oneshot::channel();
    sessions.send(
        1,
        Request::Run("select 1".into(), ParamValues::new(), reply),
    );

    // Closed before the test's runtime gets to run the task: nothing connects.
    sessions.close(1);

    assert!(sessions.consoles.is_empty());
    assert!(answer.await.is_err());
}

//! One query session per console. Each console has a task of its own that runs its
//! requests in the order they were made, on a session it opens at the first one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use df_core::plan::{Plan, analyzed_plan, plan_tree, raw_plan};
use df_core::{
    CloseAnswer, CoreError, Isolation, OnError, ParamValues, QueryTab, ScriptMode, ScriptRun,
    TxMode, TxState,
};
use df_driver_api::{Canceller, Engine};
use df_sql::explain::ExplainOptions;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{Core, Opener, Reply, answer, is_connection};

pub enum QueryCommand {
    Run {
        console: u64,
        sql: String,
        values: ParamValues,
        reply: Reply<RunReport>,
    },
    /// Asks the server for the plan of `sql`, which only `analyze` executes.
    Explain {
        console: u64,
        sql: String,
        analyze: bool,
        reply: Reply<PlanReport>,
    },
    Transaction {
        console: u64,
        request: TxRequest,
        reply: Reply<TxReport>,
    },
    Stop(u64),
    Close(u64),
}

/// What a run did, and when it started: after its wait for the console's earlier runs
/// and for the connection.
#[derive(Debug)]
pub struct RunReport {
    pub started: SystemTime,
    pub run: ScriptRun,
    /// The console's transaction after the run.
    pub tx_state: TxState,
}

/// The plan of a statement, or why there is none.
#[derive(Debug)]
pub struct PlanReport {
    pub plan: Result<Plan, CoreError>,
    /// The console's transaction after it: in manual mode an explain opens one.
    pub tx_state: TxState,
}

/// What a console asks of its transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxRequest {
    SetMode(TxMode),
    SetIsolation(Isolation),
    Commit,
    Rollback,
    /// The answer given when a console with an open transaction is closed.
    Close(CloseAnswer),
}

/// The console's transaction after a request, and why it was refused or failed.
#[derive(Debug)]
pub struct TxReport {
    pub state: TxState,
    pub error: Option<String>,
}

/// What the console chose for its transactions, kept beside the tab: it can be chosen
/// before the first run opens the session, and a later session takes it too.
#[derive(Clone, Copy, Debug, Default)]
struct TxSettings {
    mode: TxMode,
    isolation: Isolation,
}

enum Request {
    Run(String, ParamValues, Reply<RunReport>),
    Explain(String, bool, Reply<PlanReport>),
    Transaction(TxRequest, Reply<TxReport>),
}

/// Kept outside the console's task, which is busy while a statement runs.
pub(super) type CancellerSlot = Arc<Mutex<Option<Arc<dyn Canceller>>>>;

/// The schema the console's tab is in, kept outside its task for the same reason.
type SchemaSlot = Arc<Mutex<Option<String>>>;

struct ConsoleSession {
    requests: mpsc::UnboundedSender<Request>,
    canceller: CancellerSlot,
    schema: SchemaSlot,
    task: JoinHandle<()>,
}

impl ConsoleSession {
    fn end(self) {
        // Aborting first keeps the rest of a script from being sent; it drops the
        // session, and the cancel reaches the server on a connection of its own.
        self.task.abort();
        cancel(&self.canceller);
    }
}

pub(super) struct QuerySessions {
    core: Arc<Core>,
    consoles: HashMap<u64, ConsoleSession>,
}

impl QuerySessions {
    pub(super) fn new(core: Arc<Core>) -> Self {
        Self {
            core,
            consoles: HashMap::new(),
        }
    }

    pub(super) fn handle(&mut self, command: QueryCommand) {
        match command {
            QueryCommand::Run {
                console,
                sql,
                values,
                reply,
            } => self.send(console, Request::Run(sql, values, reply)),
            QueryCommand::Explain {
                console,
                sql,
                analyze,
                reply,
            } => self.send(console, Request::Explain(sql, analyze, reply)),
            QueryCommand::Transaction {
                console,
                request,
                reply,
            } => self.send(console, Request::Transaction(request, reply)),
            QueryCommand::Stop(console) => self.stop(console),
            QueryCommand::Close(console) => self.close(console),
        }
    }

    fn send(&mut self, console: u64, request: Request) {
        let session = self.consoles.entry(console).or_insert_with(|| {
            let (requests, received) = mpsc::unbounded_channel();
            let canceller = CancellerSlot::default();
            let schema = SchemaSlot::default();
            let task = tokio::spawn(work(
                self.core.clone(),
                console,
                canceller.clone(),
                schema.clone(),
                received,
                None,
            ));
            ConsoleSession {
                requests,
                canceller,
                schema,
                task,
            }
        });
        // The task ends only when `close` removes it, so it is there to receive; if it
        // panicked, dropping the reply reports that to the console.
        let _ = session.requests.send(request);
    }

    /// The schema the console's session was in after its last run; `None` before one, or
    /// when its tab cannot name it.
    pub(super) fn current_schema(&self, console: u64) -> Option<String> {
        lock(&self.consoles.get(&console)?.schema).clone()
    }

    fn stop(&self, console: u64) {
        if let Some(session) = self.consoles.get(&console) {
            cancel(&session.canceller);
        }
    }

    fn close(&mut self, console: u64) {
        if let Some(session) = self.consoles.remove(&console) {
            session.end();
        }
    }

    pub(super) fn close_all(&mut self) {
        self.consoles.drain().for_each(|(_, session)| session.end());
    }
}

pub(super) fn cancel(slot: &CancellerSlot) {
    let canceller = lock(slot).clone();
    if let Some(canceller) = canceller {
        tokio::spawn(async move {
            if let Err(err) = canceller.cancel().await {
                eprintln!("df-app: cancel failed: {err}");
            }
        });
    }
}

pub(super) fn lock<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every use replaces or clones the value whole, so a poisoned lock holds a
    // consistent value.
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn work(
    core: Arc<Core>,
    console: u64,
    canceller: CancellerSlot,
    schema: SchemaSlot,
    mut requests: mpsc::UnboundedReceiver<Request>,
    mut tab: Option<QueryTab>,
) {
    let mut settings = TxSettings::default();
    while let Some(request) = requests.recv().await {
        match request {
            Request::Run(sql, values, reply) => {
                let report = run(
                    &core, console, &mut tab, settings, &canceller, &sql, &values,
                )
                .await;
                // Before the answer, so that what is typed after it completes from here.
                *lock(&schema) = tab
                    .as_ref()
                    .and_then(|tab| tab.current_schema().map(str::to_owned));
                answer(reply, report);
            }
            Request::Explain(sql, analyze, reply) => {
                let report = explain(
                    &core, console, &mut tab, settings, &canceller, &sql, analyze,
                )
                .await;
                answer(reply, report);
            }
            Request::Transaction(request, reply) => {
                let report = transact(tab.as_mut(), &mut settings, request).await;
                answer(reply, Ok(report));
            }
        }
    }
}

async fn run(
    core: &Core,
    console: u64,
    slot: &mut Option<QueryTab>,
    settings: TxSettings,
    canceller: &CancellerSlot,
    sql: &str,
    values: &ParamValues,
) -> Result<RunReport, CoreError> {
    let tab = console_tab(core, console, slot, settings, canceller).await?;
    let started = SystemTime::now();
    let run = tab
        .run_script_with(sql, values, ScriptMode::PerStatement(OnError::Stop))
        .await;
    let mut tx_state = tab.tx_state();
    if run.first_error().is_some_and(is_connection) {
        // Its session is gone, and what was open on it: the next run opens another.
        *slot = None;
        *lock(canceller) = None;
        tx_state = TxState::Idle;
    }
    Ok(RunReport {
        started,
        run,
        tx_state,
    })
}

async fn explain(
    core: &Core,
    console: u64,
    slot: &mut Option<QueryTab>,
    settings: TxSettings,
    canceller: &CancellerSlot,
    sql: &str,
    analyze: bool,
) -> Result<PlanReport, CoreError> {
    let tab = console_tab(core, console, slot, settings, canceller).await?;
    let engine = core.config().engine;
    let plan = if analyze {
        analyzed_plan(engine, tab, sql).await
    } else {
        estimated(engine, tab, sql).await
    };
    Ok(PlanReport {
        plan,
        tx_state: tab.tx_state(),
    })
}

/// Two explains: PostgreSQL writes one format at a time. Neither executes `sql`.
async fn estimated(engine: Engine, tab: &mut QueryTab, sql: &str) -> Result<Plan, CoreError> {
    let text = raw_plan(engine, tab, sql, ExplainOptions::default()).await?;
    let tree = plan_tree(engine, tab, sql).await;
    Ok(Plan { text, tree })
}

/// The console's tab, on a session opened the first time.
async fn console_tab<'a>(
    core: &Core,
    console: u64,
    slot: &'a mut Option<QueryTab>,
    settings: TxSettings,
    canceller: &CancellerSlot,
) -> Result<&'a mut QueryTab, CoreError> {
    match slot {
        Some(tab) => Ok(tab),
        None => {
            let session = core.session(Opener::Console(console)).await?;
            let mut tab = QueryTab::new(session, &core.config(), settings.mode);
            // A new tab has no transaction open to refuse it.
            tab.set_isolation(settings.isolation)?;
            *lock(canceller) = Some(tab.canceller());
            Ok(slot.insert(tab))
        }
    }
}

/// Without a tab there is no transaction, and only the settings can change.
async fn transact(
    mut tab: Option<&mut QueryTab>,
    settings: &mut TxSettings,
    request: TxRequest,
) -> TxReport {
    let result = match tab.as_deref_mut() {
        Some(tab) => apply(tab, request).await,
        None => Ok(()),
    };
    if result.is_ok() {
        match request {
            TxRequest::SetMode(mode) => settings.mode = mode,
            TxRequest::SetIsolation(level) => settings.isolation = level,
            TxRequest::Commit | TxRequest::Rollback | TxRequest::Close(_) => {}
        }
    }
    TxReport {
        state: tab.map_or(TxState::Idle, |tab| tab.tx_state()),
        error: result.err(),
    }
}

async fn apply(tab: &mut QueryTab, request: TxRequest) -> Result<(), String> {
    match request {
        // The core's message for this is about scripts.
        TxRequest::SetMode(mode) => tab.set_tx_mode(mode).map_err(|_| {
            "a transaction is open: commit or roll it back before switching to auto commit".into()
        }),
        TxRequest::SetIsolation(level) => tab.set_isolation(level).map_err(|_| {
            "a transaction is open: commit or roll it back before changing the isolation level"
                .into()
        }),
        TxRequest::Commit | TxRequest::Close(CloseAnswer::Commit) => {
            tab.commit().await.map_err(|err| err.to_string())
        }
        TxRequest::Rollback => tab.rollback().await.map_err(|err| err.to_string()),
        TxRequest::Close(answer) => tab
            .close(Some(answer))
            .await
            .map(drop)
            .map_err(|err| err.to_string()),
    }
}

#[cfg(test)]
mod tests;

//! One query session per console. Each console has a task of its own that runs its
//! requests in the order they were made, on a session it opens at the first one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use df_core::{CoreError, OnError, QueryTab, ScriptMode, ScriptRun, TxMode};
use df_driver_api::Canceller;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{Core, Reply, answer};

pub enum QueryCommand {
    Run {
        console: u64,
        sql: String,
        reply: Reply<RunReport>,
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
}

/// Kept outside the console's task, which is busy while a statement runs.
pub(super) type CancellerSlot = Arc<Mutex<Option<Arc<dyn Canceller>>>>;

struct ConsoleSession {
    runs: mpsc::UnboundedSender<(String, Reply<RunReport>)>,
    canceller: CancellerSlot,
    task: JoinHandle<()>,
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
                reply,
            } => self.run(console, sql, reply),
            QueryCommand::Stop(console) => self.stop(console),
            QueryCommand::Close(console) => self.close(console),
        }
    }

    fn run(&mut self, console: u64, sql: String, reply: Reply<RunReport>) {
        let session = self.consoles.entry(console).or_insert_with(|| {
            let (runs, requests) = mpsc::unbounded_channel();
            let canceller = CancellerSlot::default();
            let task = tokio::spawn(work(self.core.clone(), canceller.clone(), requests));
            ConsoleSession {
                runs,
                canceller,
                task,
            }
        });
        // The task ends only when `close` removes it, so it is there to receive; if it
        // panicked, dropping the reply reports that to the console.
        let _ = session.runs.send((sql, reply));
    }

    fn stop(&self, console: u64) {
        if let Some(session) = self.consoles.get(&console) {
            cancel(&session.canceller);
        }
    }

    fn close(&mut self, console: u64) {
        if let Some(session) = self.consoles.remove(&console) {
            // Aborting first keeps the rest of a script from being sent; it drops the
            // session, and the cancel reaches the server on a connection of its own.
            session.task.abort();
            cancel(&session.canceller);
        }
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

pub(super) fn lock(slot: &CancellerSlot) -> MutexGuard<'_, Option<Arc<dyn Canceller>>> {
    // Every use replaces or clones the value whole, so a poisoned lock holds a
    // consistent value.
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn work(
    core: Arc<Core>,
    canceller: CancellerSlot,
    mut requests: mpsc::UnboundedReceiver<(String, Reply<RunReport>)>,
) {
    let mut tab = None;
    while let Some((sql, reply)) = requests.recv().await {
        answer(reply, run(&core, &mut tab, &canceller, &sql).await);
    }
}

async fn run(
    core: &Core,
    slot: &mut Option<QueryTab>,
    canceller: &CancellerSlot,
    sql: &str,
) -> Result<RunReport, CoreError> {
    let tab = match slot {
        Some(tab) => tab,
        None => {
            let tab = QueryTab::new(core.session().await?, &core.profile.config, TxMode::Auto);
            *lock(canceller) = Some(tab.canceller());
            slot.insert(tab)
        }
    };
    let started = SystemTime::now();
    let run = tab
        .run_script(sql, ScriptMode::PerStatement(OnError::Stop))
        .await;
    Ok(RunReport { started, run })
}

#[cfg(test)]
mod tests {
    use tokio::sync::oneshot;

    use super::*;

    #[tokio::test]
    async fn closing_a_console_drops_its_session_and_its_pending_run() {
        let core = Arc::new(Core::new().expect("the development source loads"));
        let mut sessions = QuerySessions::new(core);
        let (reply, answer) = oneshot::channel();
        sessions.run(1, "select 1".into(), reply);

        // Closed before the test's runtime gets to run the task: nothing connects.
        sessions.close(1);

        assert!(sessions.consoles.is_empty());
        assert!(answer.await.is_err());
    }
}

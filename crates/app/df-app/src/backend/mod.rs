//! The bridge between GPUI and the core. A Tokio runtime on its own thread owns the
//! core's objects; the UI sends it commands over a channel and awaits each answer on a
//! oneshot, so no frame ever waits on the network.
//!
//! The explorer, the table grid and every console own a session, as the core requires:
//! a long query never holds up browsing or another console, and Stop reaches the server
//! while the query is still running. The explorer's confirmed actions run on a session
//! of their own too.

mod action;
mod completion;
mod ddl;
mod export;
mod grid;
mod import;
mod keys;
mod password;
#[cfg(test)]
mod password_tests;
mod query;
mod source;
mod staging;
#[cfg(test)]
mod staging_tests;
#[cfg(test)]
pub(crate) mod tests;
mod worker;

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use df_core::grid::Dml;
use df_core::{Confirmation, CoreError, ScriptConfirmation};
use df_driver_api::{
    Engine, ErrorKind, HashFieldEdit, KeyPage, KeyValue, SchemaObjects, TableDefinition,
    TableDetails,
};
use tokio::sync::{Mutex, Notify, mpsc, oneshot};

pub use ddl::DdlRequest;
pub use export::Export;
pub use grid::{CellEdit, Edited, Failure, Page, SubmitFrom, Submitted, TableRows};
pub use import::Import;
pub use keys::{KeyAt, KeySearch};
pub use password::PasswordRequest;
use password::Passwords;
pub use query::{Plan, PlanReport, QueryCommand, RunReport, TxReport, TxRequest};
pub use source::{ActiveSource, DataSource, NO_SOURCE, profile_store};
pub use staging::{Changed, NewRow, Original, Place, RowAt, Staging};
use worker::{Core, answer, get_or_open};

/// Rows the table grid reads per page, until another size is chosen.
const PAGE_SIZE: usize = 200;

fn default_page_size() -> Arc<AtomicUsize> {
    Arc::new(AtomicUsize::new(PAGE_SIZE))
}

type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

pub enum Command {
    Browse(BrowseCommand),
    Query(QueryCommand),
}

/// What the explorer and the table grid ask for.
pub enum BrowseCommand {
    Schemas(Reply<Vec<String>>),
    Complete(completion::CompletionRequest),
    Schema(String, Reply<SchemaObjects>),
    /// Reads a table's columns, keys and indexes; kept until its schema is listed again.
    TableDetails(String, String, Reply<TableDetails>),
    OpenTable(String, String, Reply<Page>),
    /// Opens the table again with pages of this many rows.
    ResizePages(usize, TableRows, Reply<Page>),
    /// Moves the open table's window to a 1-based row.
    GotoRow(u64, Reply<Page>),
    /// Applies a WHERE and ORDER BY to the open table.
    ApplyFilter(String, String, Reply<Page>),
    EditCell(CellEdit, Reply<Edited>),
    Submit(SubmitFrom, Reply<Submitted>),
    Revert(Reply<()>),
    /// Changes what is pending: a new or deleted row, or one change reverted.
    Stage(Staging, Reply<Changed>),
    Preview(Reply<Vec<Dml>>),
    CountRows(Reply<u64>),
    Export(Export, Reply<u64>),
    Import(Import, Reply<u64>),
    /// Cancels the count on the server.
    StopCount,
    /// Runs the statement the user confirmed.
    RunAction(Confirmation, Reply<()>),
    /// Runs a confirmed script, such as a new table's, on the same session.
    RunScript(ScriptConfirmation, Reply<()>),
    /// Cancels either on the server.
    StopAction,
    /// Reads a DDL script, in the syntax of the engine.
    GenerateDdl(Engine, DdlRequest, Reply<String>),
    /// Reads what the server has of one table.
    TableDefinition(String, String, Reply<TableDefinition>),
    /// Drops the sessions a lost connection left behind; the next request opens others.
    Reconnect,
    Keys(KeySearch, Reply<KeyPage>),
    OpenKey(KeyAt, Reply<KeyValue>),
    /// Saves a hash field and reads the hash again.
    EditField(KeyAt, HashFieldEdit, Reply<KeyValue>),
}

/// The UI's handle on the core thread; cheap to clone into each panel.
#[derive(Clone, Debug)]
pub struct Backend {
    commands: mpsc::UnboundedSender<Command>,
    /// The source every session opens on, or why there is none.
    source: Result<DataSource, Arc<str>>,
    /// Rows the table grid reads per page, as the core has it.
    page_size: Arc<AtomicUsize>,
    /// The setting `page_size` last followed.
    page_size_setting: Arc<AtomicUsize>,
    /// Told when a request finds the server gone.
    lost: Arc<Notify>,
    /// The passwords the core waits for; the project on screen takes them.
    passwords: Arc<Mutex<mpsc::UnboundedReceiver<PasswordRequest>>>,
}

impl Backend {
    /// Starts the core thread on the active source. Sessions open on first use, so a
    /// server that is down shows up as an error in the panel that needed it. Without a
    /// source there is no core, and every request is refused with the reason.
    pub fn start(active: Result<ActiveSource, String>) -> anyhow::Result<Self> {
        let (commands, receiver) = mpsc::unbounded_channel();
        let page_size = default_page_size();
        let (passwords, requests) = Passwords::new();
        let source = match active {
            Ok(active) => {
                let source = DataSource::from(&active);
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_name("df-core")
                    .enable_all()
                    .build()?;
                let mut core = Core::new(active);
                core.page_size = page_size.clone();
                core.passwords = passwords;
                let core = Arc::new(core);
                std::thread::Builder::new()
                    .name("df-core".into())
                    .spawn(move || runtime.block_on(worker::serve(core, receiver)))?;
                Ok(source)
            }
            Err(why) => Err(why.into()),
        };
        Ok(Self {
            commands,
            source,
            page_size,
            page_size_setting: default_page_size(),
            lost: Arc::default(),
            passwords: Arc::new(Mutex::new(requests)),
        })
    }

    pub fn page_size(&self) -> usize {
        self.page_size.load(Ordering::Relaxed)
    }

    /// The page size of the next table: `setting` when it has changed, and otherwise the
    /// size chosen since.
    pub fn follow_page_size(&self, setting: usize) -> usize {
        if self.page_size_setting.swap(setting, Ordering::Relaxed) != setting {
            self.page_size.store(setting, Ordering::Relaxed);
        }
        self.page_size()
    }

    pub fn source(&self) -> Result<&DataSource, &str> {
        self.source.as_ref().map_err(|why| why.as_ref())
    }

    /// The active source's name; empty without one.
    pub fn source_name(&self) -> String {
        self.source()
            .map_or_else(|_| String::new(), |source| source.name.clone())
    }

    /// The active source's engine. Without a source nothing is ever read, so the engine
    /// given then is never used.
    pub fn engine(&self) -> Engine {
        self.source()
            .map_or(Engine::Postgres, |source| source.engine)
    }

    /// A backend with no core behind it: every request fails, and nothing connects.
    #[cfg(test)]
    pub fn disconnected() -> Self {
        Self::fake().0
    }

    /// A backend whose requests the test receives and answers itself.
    #[cfg(test)]
    pub fn fake() -> (Self, mpsc::UnboundedReceiver<Command>) {
        Self::fake_on(Engine::Postgres)
    }

    /// [`Self::fake`] for a source of `engine`.
    #[cfg(test)]
    pub fn fake_on(engine: Engine) -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (commands, receiver) = mpsc::unbounded_channel();
        let source = Ok(DataSource {
            name: "fixture".to_owned(),
            engine,
            database: "shop".to_owned(),
        });
        let backend = Self {
            commands,
            source,
            page_size: default_page_size(),
            page_size_setting: default_page_size(),
            lost: Arc::default(),
            passwords: Arc::new(Mutex::new(Passwords::new().1)),
        };
        (backend, receiver)
    }

    /// Waits until a request finds that the server cannot be reached.
    pub fn connection_lost(&self) -> impl Future<Output = ()> + use<> {
        let lost = self.lost.clone();
        async move { lost.notified().await }
    }

    /// Has the next requests open new sessions. A console whose connection was lost does
    /// it by itself.
    pub fn reconnect(&self) {
        self.send(Command::Browse(BrowseCommand::Reconnect));
    }

    pub fn schemas(&self) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
        self.browse(BrowseCommand::Schemas)
    }

    /// Lists the schema's objects as they are on the server now.
    pub fn schema(
        &self,
        schema: &str,
    ) -> impl Future<Output = Result<SchemaObjects, String>> + use<> {
        let schema = schema.to_owned();
        self.browse(move |reply| BrowseCommand::Schema(schema, reply))
    }

    /// The table's columns, keys and indexes, for the explorer.
    pub fn table_details(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<TableDetails, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::TableDetails(schema, table, reply))
    }

    /// Runs a confirmed statement on the explorer's session for actions.
    pub fn run_action(
        &self,
        confirmation: Confirmation,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        self.browse(move |reply| BrowseCommand::RunAction(confirmation, reply))
    }

    /// Runs the script shown to the user, on the same session.
    pub fn run_script(
        &self,
        confirmation: ScriptConfirmation,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        self.browse(move |reply| BrowseCommand::RunScript(confirmation, reply))
    }

    /// Cancels the action that is running; its result reports the cancel.
    pub fn stop_action(&self) {
        self.send(Command::Browse(BrowseCommand::StopAction));
    }

    /// Reads the DDL script of an object from the server's catalog.
    pub fn generate_ddl(
        &self,
        engine: Engine,
        request: DdlRequest,
    ) -> impl Future<Output = Result<String, String>> + use<> {
        self.browse(move |reply| BrowseCommand::GenerateDdl(engine, request, reply))
    }

    /// Reads a table's definition from the server's catalog.
    pub fn table_definition(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<TableDefinition, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::TableDefinition(schema, table, reply))
    }

    /// Runs `sql` on the console's own session, stopping at the first failure.
    pub fn run(
        &self,
        console: u64,
        sql: &str,
    ) -> impl Future<Output = Result<RunReport, String>> + use<> {
        let sql = sql.to_owned();
        let answer = self.ask(move |reply| {
            Command::Query(QueryCommand::Run {
                console,
                sql,
                reply,
            })
        });
        let lost = self.lost.clone();
        async move {
            let answer = answer.await;
            if let Some(error) = answer
                .as_ref()
                .ok()
                .and_then(|report| report.run.first_error())
            {
                tell(&lost, error);
            }
            answer
        }
    }

    /// The plan of `sql` from the console's own session, after the runs sent before.
    pub fn explain(
        &self,
        console: u64,
        sql: &str,
    ) -> impl Future<Output = Result<PlanReport, String>> + use<> {
        let sql = sql.to_owned();
        self.ask(move |reply| {
            Command::Query(QueryCommand::Explain {
                console,
                sql,
                reply,
            })
        })
    }

    /// Acts on the console's transaction, after the runs sent before.
    pub fn transaction(
        &self,
        console: u64,
        request: TxRequest,
    ) -> impl Future<Output = Result<TxReport, String>> + use<> {
        self.ask(move |reply| {
            Command::Query(QueryCommand::Transaction {
                console,
                request,
                reply,
            })
        })
    }

    /// Cancels the console's running statement on the server; its result reports the
    /// cancel.
    pub fn stop(&self, console: u64) {
        self.send(Command::Query(QueryCommand::Stop(console)));
    }

    /// Ends the console's session, cancelling what it runs.
    pub fn close(&self, console: u64) {
        self.send(Command::Query(QueryCommand::Close(console)));
    }

    fn send(&self, command: Command) {
        // A stopped core thread has no session left to act on.
        let _ = self.commands.send(command);
    }

    fn browse<T, F>(&self, command: F) -> impl Future<Output = Result<T, String>> + use<T, F>
    where
        F: FnOnce(Reply<T>) -> BrowseCommand,
    {
        self.ask(|reply| Command::Browse(command(reply)))
    }

    fn ask<T, F>(&self, command: F) -> impl Future<Output = Result<T, String>> + use<T, F>
    where
        F: FnOnce(Reply<T>) -> Command,
    {
        let (reply, answer) = oneshot::channel();
        let stopped = || "the core thread has stopped".to_owned();
        let sent = match self.source() {
            Ok(_) => self.commands.send(command(reply)).map_err(|_| stopped()),
            Err(why) => Err(why.to_owned()),
        };
        let lost = self.lost.clone();
        async move {
            sent?;
            let answer = answer.await.map_err(|_| stopped())?;
            answer.map_err(|error| {
                tell(&lost, &error);
                error.to_string()
            })
        }
    }
}

/// Tells who waits on `lost` when `error` is a connection's.
fn tell(lost: &Notify, error: &CoreError) {
    if is_connection(error) {
        lost.notify_one();
    }
}

/// PostgreSQL's codes for a session the server itself ended, which come as an answer to
/// the statement that was running.
const SESSION_ENDED: [&str; 2] = ["57P01", "57P02"];

fn is_connection(error: &CoreError) -> bool {
    error.driver_error().is_some_and(|error| {
        let code = error.code.as_deref();
        error.kind == ErrorKind::Connection
            || code.is_some_and(|code| SESSION_ENDED.contains(&code))
    })
}

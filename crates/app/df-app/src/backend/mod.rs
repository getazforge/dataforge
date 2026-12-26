//! The bridge between GPUI and the core. A Tokio runtime on its own thread owns the
//! core's objects; the UI sends it commands over a channel and awaits each answer on a
//! oneshot, so no frame ever waits on the network.
//!
//! The explorer, the table grid and every console own a session, as the core requires:
//! a long query never holds up browsing or another console, and Stop reaches the server
//! while the query is still running. The explorer's confirmed actions run on a session
//! of their own too.

mod action;
mod ddl;
mod grid;
mod query;

use std::future::Future;
use std::sync::Arc;

use df_core::{
    Confirmation, ConnectionProfile, CoreError, Explorer, QueryTab, ScriptConfirmation, TableGrid,
    open_session,
};
use df_driver_api::{Engine, SchemaObjects, Session, TableDefinition};
use forge_secrets::MemoryStore;
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::dev_source;
pub use ddl::DdlRequest;
pub use grid::{CellEdit, Edited, Page, Submitted};
pub use query::{Plan, PlanReport, QueryCommand, RunReport, TxReport, TxRequest};

/// Rows the table grid reads per page.
pub const PAGE_SIZE: usize = 200;

type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

pub enum Command {
    Browse(BrowseCommand),
    Query(QueryCommand),
}

/// What the explorer and the table grid ask for.
pub enum BrowseCommand {
    Schemas(Reply<Vec<String>>),
    Schema(String, Reply<SchemaObjects>),
    OpenTable(String, String, Reply<Page>),
    /// Moves the open table's window to a 1-based row.
    GotoRow(u64, Reply<Page>),
    /// Applies a WHERE and ORDER BY to the open table.
    ApplyFilter(String, String, Reply<Page>),
    EditCell(CellEdit, Reply<Edited>),
    /// Sends the pending changes; the number is the first row on screen.
    Submit(u64, Reply<Submitted>),
    Revert(Reply<()>),
    CountRows(Reply<u64>),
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
}

/// The UI's handle on the core thread; cheap to clone into each panel.
#[derive(Clone, Debug)]
pub struct Backend {
    commands: mpsc::UnboundedSender<Command>,
}

impl Backend {
    /// Starts the core thread. Sessions open on first use, so a server that is down
    /// shows up as an error in the panel that needed it.
    pub fn start() -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("df-core")
            .enable_all()
            .build()?;
        let (commands, receiver) = mpsc::unbounded_channel();
        let core = Arc::new(Core::new()?);
        std::thread::Builder::new()
            .name("df-core".into())
            .spawn(move || runtime.block_on(serve(core, receiver)))?;
        Ok(Self { commands })
    }

    /// A backend with no core behind it: every request fails, and nothing connects.
    #[cfg(test)]
    pub fn disconnected() -> Self {
        Self::fake().0
    }

    /// A backend whose requests the test receives and answers itself.
    #[cfg(test)]
    pub fn fake() -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (commands, receiver) = mpsc::unbounded_channel();
        (Self { commands }, receiver)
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
        self.ask(move |reply| {
            Command::Query(QueryCommand::Run {
                console,
                sql,
                reply,
            })
        })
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
        let sent = self.commands.send(command(reply)).is_ok();
        async move {
            let stopped = || "the core thread has stopped".to_owned();
            if !sent {
                return Err(stopped());
            }
            answer
                .await
                .map_err(|_| stopped())?
                .map_err(|err| err.to_string())
        }
    }
}

async fn serve(core: Arc<Core>, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut queries = query::QuerySessions::new(core.clone());
    while let Some(command) = commands.recv().await {
        match command {
            // Taken in order, so that a run never reopens a session closed after it.
            Command::Query(command) => queries.handle(command),
            Command::Browse(command) => {
                let core = core.clone();
                tokio::spawn(async move { core.handle(command).await });
            }
        }
    }
}

/// The core objects behind the UI, one session each.
#[derive(Debug)]
struct Core {
    profile: ConnectionProfile,
    secrets: MemoryStore,
    explorer: Mutex<Option<Explorer>>,
    grid: Mutex<Option<TableGrid>>,
    /// Set while the grid counts or filters, the two statements that can take long.
    grid_running: query::CancellerSlot,
    /// Never a console's session, which may be in the middle of a run.
    action_tab: Mutex<Option<QueryTab>>,
    action_canceller: query::CancellerSlot,
    /// For DDL and table definitions, so that reading a large schema never holds up browsing.
    ddl_session: Mutex<Option<Box<dyn Session>>>,
}

impl Core {
    fn new() -> anyhow::Result<Self> {
        Ok(Self {
            profile: dev_source::profile(),
            secrets: dev_source::secrets()?,
            explorer: Mutex::default(),
            grid: Mutex::default(),
            grid_running: Default::default(),
            action_tab: Mutex::default(),
            action_canceller: Default::default(),
            ddl_session: Mutex::default(),
        })
    }

    async fn handle(&self, command: BrowseCommand) {
        match command {
            BrowseCommand::Schemas(reply) => answer(reply, self.schemas().await),
            BrowseCommand::Schema(schema, reply) => answer(reply, self.schema(&schema).await),
            BrowseCommand::OpenTable(schema, table, reply) => {
                answer(reply, self.open_table(&schema, &table).await)
            }
            BrowseCommand::GotoRow(row, reply) => answer(reply, self.goto_row(row).await),
            BrowseCommand::ApplyFilter(filter, order, reply) => {
                answer(reply, self.apply_filter(&filter, &order).await)
            }
            BrowseCommand::EditCell(edit, reply) => answer(reply, self.edit_cell(edit).await),
            BrowseCommand::Submit(row, reply) => answer(reply, self.submit(row).await),
            BrowseCommand::Revert(reply) => answer(reply, self.revert().await),
            BrowseCommand::CountRows(reply) => answer(reply, self.count_rows().await),
            BrowseCommand::StopCount => self.stop_grid(),
            BrowseCommand::RunAction(confirmation, reply) => {
                answer(reply, self.run_action(confirmation).await)
            }
            BrowseCommand::RunScript(confirmation, reply) => {
                answer(reply, self.run_script(confirmation).await)
            }
            BrowseCommand::StopAction => query::cancel(&self.action_canceller),
            BrowseCommand::GenerateDdl(engine, request, reply) => {
                answer(reply, self.generate_ddl(engine, request).await)
            }
            BrowseCommand::TableDefinition(schema, table, reply) => {
                answer(reply, self.table_definition(&schema, &table).await)
            }
        }
    }

    async fn session(&self) -> Result<Box<dyn Session>, CoreError> {
        open_session(&self.profile, &self.secrets).await
    }

    async fn explorer_session(&self) -> Result<Explorer, CoreError> {
        Ok(Explorer::new(self.session().await?))
    }

    async fn schemas(&self) -> Result<Vec<String>, CoreError> {
        let mut explorer = self.explorer.lock().await;
        let explorer = get_or_open(&mut explorer, self.explorer_session()).await?;
        explorer.schemas().await
    }

    async fn schema(&self, schema: &str) -> Result<SchemaObjects, CoreError> {
        let mut explorer = self.explorer.lock().await;
        let explorer = get_or_open(&mut explorer, self.explorer_session()).await?;
        explorer.refresh(schema).await.cloned()
    }
}

fn answer<T>(reply: Reply<T>, result: Result<T, CoreError>) {
    // A closed channel means the UI no longer waits for the answer.
    let _ = reply.send(result);
}

/// The object in `slot`, opened by `open` the first time.
async fn get_or_open<T>(
    slot: &mut Option<T>,
    open: impl Future<Output = Result<T, CoreError>>,
) -> Result<&mut T, CoreError> {
    match slot {
        Some(value) => Ok(value),
        None => Ok(slot.insert(open.await?)),
    }
}

//! The bridge between GPUI and the core. A Tokio runtime on its own thread owns the
//! core's objects; the UI sends it commands over a channel and awaits each answer on a
//! oneshot, so no frame ever waits on the network.
//!
//! The explorer, the table grid and the query tab each own a session, as the core
//! requires, and every command runs in its own task: a long query never holds up
//! browsing, and Stop reaches the server while the query is still running.

use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use df_core::grid::Window;
use df_core::{
    ConnectionProfile, CoreError, Explorer, OnError, QueryTab, ScriptMode, StatementResult,
    TableGrid, TxMode, open_session,
};
use df_driver_api::{Canceller, ConnectionConfig, Engine, SchemaObjects, Session, SslMode};
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};
use tokio::sync::{Mutex, mpsc, oneshot};

/// Rows the table grid reads per page.
pub const PAGE_SIZE: usize = 200;

/// The spike's only data source: the loopback-only `dfaudit-pg-a` container, whose
/// throwaway password holds synthetic data only.
const SOURCE: &str = "dfaudit-pg-a";
const PASSWORD: &str = "Audit_pass1!";

type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

enum Command {
    Schemas(Reply<Vec<String>>),
    Schema(String, Reply<SchemaObjects>),
    OpenTable(String, String, Reply<Window>),
    /// Moves the open table's window to a 1-based row.
    GotoRow(u64, Reply<Window>),
    Run(String, Reply<Vec<StatementResult>>),
    Stop,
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

    pub fn schemas(&self) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
        self.ask(Command::Schemas)
    }

    pub fn schema(
        &self,
        schema: &str,
    ) -> impl Future<Output = Result<SchemaObjects, String>> + use<> {
        let schema = schema.to_owned();
        self.ask(move |reply| Command::Schema(schema, reply))
    }

    /// Opens a table on a new session, replacing the table open before.
    pub fn open_table(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Window, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.ask(move |reply| Command::OpenTable(schema, table, reply))
    }

    pub fn goto_row(&self, row: u64) -> impl Future<Output = Result<Window, String>> + use<> {
        self.ask(move |reply| Command::GotoRow(row, reply))
    }

    pub fn run(
        &self,
        sql: &str,
    ) -> impl Future<Output = Result<Vec<StatementResult>, String>> + use<> {
        let sql = sql.to_owned();
        self.ask(move |reply| Command::Run(sql, reply))
    }

    /// Cancels the running statement on the server; its result reports the cancel.
    pub fn stop(&self) {
        // A stopped core thread has nothing to cancel.
        let _ = self.commands.send(Command::Stop);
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
    while let Some(command) = commands.recv().await {
        let core = core.clone();
        tokio::spawn(async move { core.handle(command).await });
    }
}

/// The core objects behind the UI, one session each.
#[derive(Debug)]
struct Core {
    profile: ConnectionProfile,
    secrets: MemoryStore,
    explorer: Mutex<Option<Explorer>>,
    grid: Mutex<Option<TableGrid>>,
    query: Mutex<Option<QueryTab>>,
    /// Kept outside `query`, whose lock a running statement holds.
    query_canceller: StdMutex<Option<Arc<dyn Canceller>>>,
}

impl Core {
    /// The password lives in an in-memory store, never in the OS keychain.
    fn new() -> anyhow::Result<Self> {
        let secrets = MemoryStore::default();
        secrets.set(&SecretRef::new(SOURCE), Secret::new(PASSWORD.to_owned()))?;
        Ok(Self {
            profile: ConnectionProfile {
                config: ConnectionConfig {
                    name: SOURCE.to_owned(),
                    engine: Engine::Postgres,
                    host: "127.0.0.1".to_owned(),
                    host_addr: None,
                    port: 55432,
                    database: "shop".to_owned(),
                    user: Some("audit".to_owned()),
                    read_only: false,
                    ssl_mode: SslMode::Disable,
                },
                password: Some(SecretRef::new(SOURCE)),
                application_name: None,
                ssh: None,
            },
            secrets,
            explorer: Mutex::default(),
            grid: Mutex::default(),
            query: Mutex::default(),
            query_canceller: StdMutex::default(),
        })
    }

    async fn handle(&self, command: Command) {
        match command {
            Command::Schemas(reply) => answer(reply, self.schemas().await),
            Command::Schema(schema, reply) => answer(reply, self.schema(&schema).await),
            Command::OpenTable(schema, table, reply) => {
                answer(reply, self.open_table(&schema, &table).await)
            }
            Command::GotoRow(row, reply) => answer(reply, self.goto_row(row).await),
            Command::Run(sql, reply) => answer(reply, self.run(&sql).await),
            Command::Stop => self.stop().await,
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
        explorer.schema(schema).await.cloned()
    }

    async fn open_table(&self, schema: &str, table: &str) -> Result<Window, CoreError> {
        let mut grid = self.grid.lock().await;
        // Close the previous table's session before opening the next one.
        *grid = None;
        let session = self.session().await?;
        let engine = self.profile.config.engine;
        let opened = TableGrid::open(session, engine, schema, table, PAGE_SIZE).await?;
        Ok(grid.insert(opened).window().clone())
    }

    async fn goto_row(&self, row: u64) -> Result<Window, CoreError> {
        let mut grid = self.grid.lock().await;
        let grid = grid
            .as_mut()
            .ok_or_else(|| CoreError::UnexpectedResult("no table is open".into()))?;
        grid.goto_row(row).await?;
        Ok(grid.window().clone())
    }

    async fn run(&self, sql: &str) -> Result<Vec<StatementResult>, CoreError> {
        let mut query = self.query.lock().await;
        let query = get_or_open(&mut query, async {
            let tab = QueryTab::new(self.session().await?, &self.profile.config, TxMode::Auto);
            *self.canceller() = Some(tab.canceller());
            Ok(tab)
        })
        .await?;
        // Stops at the first failure, as the console did before scripts had options.
        let mode = ScriptMode::PerStatement(OnError::Stop);
        Ok(query.run_script(sql, mode).await.statements)
    }

    async fn stop(&self) {
        let canceller = self.canceller().clone();
        if let Some(canceller) = canceller
            && let Err(err) = canceller.cancel().await
        {
            eprintln!("df-spike: cancel failed: {err}");
        }
    }

    fn canceller(&self) -> std::sync::MutexGuard<'_, Option<Arc<dyn Canceller>>> {
        // Every use replaces or clones the value whole, so a poisoned lock holds a
        // consistent value.
        self.query_canceller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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

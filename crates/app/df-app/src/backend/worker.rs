//! The core thread: takes the commands and owns the sessions they run on.

use std::future::Future;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, PoisonError, RwLock};

use df_core::{CoreError, Explorer, KeyBrowser, OpenSessions, QueryTab, TableGrid, ValuePanel};
use df_driver_api::{ConnectionConfig, SchemaObjects, Session, TableDetails};
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinSet;

use super::{
    ActiveSource, BrowseCommand, Command, Opener, Reply, default_page_size, import::sample_file,
    password::Passwords, query,
};

pub(super) async fn serve(core: Core, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut core = Arc::new(core);
    let mut queries = query::QuerySessions::new(core.clone());
    let mut browsing = JoinSet::new();
    while let Some(command) = commands.recv().await {
        // Those that ended since the last command.
        while browsing.try_join_next().is_some() {}
        match command {
            // Taken in order, so that a run never reopens a session closed after it.
            Command::Query(command) => queries.handle(command),
            Command::Browse(mut command) => {
                // Read here: the console's task can be busy with a statement.
                if let BrowseCommand::Complete(request) = &mut command {
                    request.current_schema = queries.current_schema(request.console);
                }
                let core = core.clone();
                browsing.spawn(async move { core.handle(command).await });
            }
            Command::Take(source) => core.take(*source),
            Command::EndSessions => {
                // Nothing is waited for: a server that does not answer has the locks. The
                // sessions go with the core once their tasks are dropped, and what runs is
                // cancelled over connections of its own.
                core.stop_all();
                queries.close_all();
                browsing = JoinSet::new();
                core = Arc::new(core.renewed());
                queries = query::QuerySessions::new(core.clone());
            }
        }
    }
}

/// The core objects behind the UI, one session each.
#[derive(Debug)]
pub(super) struct Core {
    source: RwLock<ActiveSource>,
    pub(super) passwords: Passwords,
    /// Those open now, as the source's [`Backend`](super::Backend) lists them.
    pub(super) sessions: Arc<OpenSessions<Opener>>,
    pub(super) explorer: Mutex<Option<Explorer>>,
    pub(super) grid: Mutex<Option<TableGrid>>,
    /// Rows the grid reads per page.
    pub(super) page_size: Arc<AtomicUsize>,
    /// Set while the grid counts or filters, the two statements that can take long.
    pub(super) grid_running: query::CancellerSlot,
    /// Never a console's session, which may be in the middle of a run.
    pub(super) action_tab: Mutex<Option<QueryTab>>,
    pub(super) action_canceller: query::CancellerSlot,
    /// For DDL and table definitions, so that reading a large schema never holds up browsing.
    pub(super) ddl_session: Mutex<Option<Box<dyn Session>>>,
    /// For usages and texts, which can take long to find.
    pub(super) search_session: Mutex<Option<Box<dyn Session>>>,
    pub(super) search_running: query::CancellerSlot,
    pub(super) keys: Mutex<Option<KeyBrowser>>,
    /// The value read in parts, with its session.
    pub(super) value: Mutex<Option<ValuePanel>>,
}

impl Core {
    pub(super) fn new(source: ActiveSource) -> Self {
        Self {
            source: RwLock::new(source),
            // Nobody to ask until the sources put their own.
            passwords: Passwords::nobody(),
            sessions: Arc::default(),
            explorer: Mutex::default(),
            grid: Mutex::default(),
            page_size: default_page_size(),
            grid_running: Default::default(),
            action_tab: Mutex::default(),
            action_canceller: Default::default(),
            ddl_session: Mutex::default(),
            search_session: Mutex::default(),
            search_running: Default::default(),
            keys: Mutex::default(),
            value: Mutex::default(),
        }
    }

    /// The same source, with no session open.
    fn renewed(&self) -> Self {
        let mut core = Self::new(self.source());
        core.passwords = self.passwords.renewed();
        core.sessions = self.sessions.clone();
        core.page_size = self.page_size.clone();
        core
    }

    pub(super) fn source(&self) -> ActiveSource {
        // Replaced whole, so a poisoned lock holds a consistent value.
        let source = self.source.read().unwrap_or_else(PoisonError::into_inner);
        source.clone()
    }

    fn take(&self, source: ActiveSource) {
        *self.source.write().unwrap_or_else(PoisonError::into_inner) = source;
    }

    pub(super) fn config(&self) -> ConnectionConfig {
        self.source().saved.profile.config
    }

    /// Cancels the statements that can take long, on the server.
    fn stop_all(&self) {
        self.stop_grid();
        query::cancel(&self.action_canceller);
        query::cancel(&self.search_running);
    }

    async fn handle(&self, command: BrowseCommand) {
        match command {
            BrowseCommand::Schemas(reply) => answer(reply, self.schemas().await),
            BrowseCommand::Complete(request) => self.complete(request).await,
            BrowseCommand::Schema(schema, reply) => answer(reply, self.schema(&schema).await),
            BrowseCommand::TableDetails(schema, table, reply) => {
                answer(reply, self.table_details(&schema, &table).await)
            }
            BrowseCommand::Types(schema, reply) => answer(reply, self.types(&schema).await),
            BrowseCommand::Diagram(schema, reply) => self.diagram(&schema, reply).await,
            BrowseCommand::DiagramTable(schema, table, reply) => {
                answer(reply, self.diagram_table(&schema, table).await)
            }
            BrowseCommand::OpenTable(schema, table, reply) => {
                answer(reply, self.open_table(&schema, &table).await)
            }
            BrowseCommand::Referencing(schema, table, reply) => {
                answer(reply, self.referencing(&schema, &table).await)
            }
            BrowseCommand::ResizePages(size, rows, reply) => {
                answer(reply, self.resize_pages(size, &rows).await)
            }
            BrowseCommand::GotoRow(row, reply) => answer(reply, self.goto_row(row).await),
            BrowseCommand::ApplyFilter(filter, order, reply) => {
                answer(reply, self.apply_filter(&filter, &order).await)
            }
            BrowseCommand::EditCell(edit, reply) => answer(reply, self.edit_cell(edit).await),
            BrowseCommand::Submit(from, reply) => answer(reply, self.submit(from).await),
            BrowseCommand::Revert(reply) => answer(reply, self.revert().await),
            BrowseCommand::Stage(staging, reply) => answer(reply, self.stage(staging).await),
            BrowseCommand::Paste(rows, reply) => answer(reply, self.paste(rows).await),
            BrowseCommand::Preview(reply) => answer(reply, self.preview().await),
            BrowseCommand::CountRows(reply) => answer(reply, self.count_rows().await),
            BrowseCommand::Export(export, reply) => answer(reply, self.export_table(export).await),
            BrowseCommand::ExportText(export, reply) => {
                answer(reply, self.export_text(export).await)
            }
            BrowseCommand::SampleTable(rows, reply) => answer(reply, self.sample_table(rows).await),
            BrowseCommand::Import(import, reply) => answer(reply, self.import_table(import).await),
            BrowseCommand::SampleFile(path, format, header, reply) => answer(
                reply,
                sample_file(self.config().engine, path, format, header).await,
            ),
            BrowseCommand::LendSession(reply) => answer(reply, self.lend_session().await),
            BrowseCommand::Copy(request, reply) => answer(reply, self.copy_table(request).await),
            BrowseCommand::Compare(request, reply) => {
                answer(reply, self.compare_tables(request).await)
            }
            BrowseCommand::CompareStructure(request, reply) => {
                answer(reply, self.compare_structure(request).await)
            }
            BrowseCommand::RunTool(request, reply) => self.run_tool(request, reply).await,
            BrowseCommand::ToolCommand(job, reply) => answer(reply, self.tool_command(&job)),
            BrowseCommand::ReadScript(options, reply) => self.read_script(options, reply).await,
            BrowseCommand::StopCount => self.stop_grid(),
            BrowseCommand::RunAction(confirmation, reply) => {
                answer(reply, self.run_action(confirmation).await)
            }
            BrowseCommand::RunScript(confirmation, reply) => {
                answer(reply, self.run_script(confirmation).await)
            }
            BrowseCommand::CloseSession(id, opener) => self.close_session(id, opener).await,
            BrowseCommand::Reconnect => self.drop_sessions().await,
            BrowseCommand::StopAction => query::cancel(&self.action_canceller),
            BrowseCommand::GenerateDdl(engine, request, reply) => {
                answer(reply, self.generate_ddl(engine, request).await)
            }
            BrowseCommand::Document(request, reply) => answer(reply, self.document(request).await),
            BrowseCommand::Usages(target, listed, reply) => {
                answer(reply, self.usages(&target, &listed).await)
            }
            BrowseCommand::SearchText(query, schema, table, reply) => {
                answer(reply, self.search_text(&query, &schema, &table).await)
            }
            BrowseCommand::ReadValue(at, reply) => self.read_value(at, reply).await,
            BrowseCommand::StopSearch => query::cancel(&self.search_running),
            BrowseCommand::Keys(search, reply) => answer(reply, self.list_keys(search).await),
            BrowseCommand::OpenKey(at, reply) => answer(reply, self.open_key(at).await),
            BrowseCommand::EditField(at, edit, reply) => {
                answer(reply, self.edit_field(at, edit).await)
            }
            BrowseCommand::TableDefinition(schema, table, reply) => {
                answer(reply, self.table_definition(&schema, &table).await)
            }
        }
    }

    pub(super) async fn explorer_session(&self) -> Result<Explorer, CoreError> {
        Ok(Explorer::new(self.session(Opener::Explorer).await?))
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

    async fn table_details(&self, schema: &str, table: &str) -> Result<TableDetails, CoreError> {
        let mut explorer = self.explorer.lock().await;
        let explorer = get_or_open(&mut explorer, self.explorer_session()).await?;
        explorer.table(schema, table).await.cloned()
    }

    async fn types(&self, schema: &str) -> Result<Vec<String>, CoreError> {
        let mut explorer = self.explorer.lock().await;
        let explorer = get_or_open(&mut explorer, self.explorer_session()).await?;
        explorer.types(schema).await
    }
}

pub(super) fn answer<T>(reply: Reply<T>, result: Result<T, CoreError>) {
    // A closed channel means the UI no longer waits for the answer.
    let _ = reply.send(result);
}

/// The object in `slot`, opened by `open` the first time.
pub(super) async fn get_or_open<T>(
    slot: &mut Option<T>,
    open: impl Future<Output = Result<T, CoreError>>,
) -> Result<&mut T, CoreError> {
    match slot {
        Some(value) => Ok(value),
        None => Ok(slot.insert(open.await?)),
    }
}

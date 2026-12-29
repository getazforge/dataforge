//! The core thread: takes the commands and owns the sessions they run on.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use df_core::{CoreError, Explorer, KeyBrowser, QueryTab, TableGrid, open_session};
use df_driver_api::{ConnectionConfig, SchemaObjects, Session, TableDetails};
use tokio::sync::{Mutex, mpsc};

use super::{ActiveSource, BrowseCommand, Command, Reply, default_page_size, query};

pub(super) async fn serve(core: Arc<Core>, mut commands: mpsc::UnboundedReceiver<Command>) {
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
pub(super) struct Core {
    source: ActiveSource,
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
    pub(super) keys: Mutex<Option<KeyBrowser>>,
}

impl Core {
    pub(super) fn new(source: ActiveSource) -> Self {
        Self {
            source,
            explorer: Mutex::default(),
            grid: Mutex::default(),
            page_size: default_page_size(),
            grid_running: Default::default(),
            action_tab: Mutex::default(),
            action_canceller: Default::default(),
            ddl_session: Mutex::default(),
            keys: Mutex::default(),
        }
    }

    pub(super) fn config(&self) -> &ConnectionConfig {
        &self.source.saved.profile.config
    }

    async fn handle(&self, command: BrowseCommand) {
        match command {
            BrowseCommand::Schemas(reply) => answer(reply, self.schemas().await),
            BrowseCommand::Complete(request) => self.complete(request).await,
            BrowseCommand::Schema(schema, reply) => answer(reply, self.schema(&schema).await),
            BrowseCommand::TableDetails(schema, table, reply) => {
                answer(reply, self.table_details(&schema, &table).await)
            }
            BrowseCommand::OpenTable(schema, table, reply) => {
                answer(reply, self.open_table(&schema, &table).await)
            }
            BrowseCommand::ResizePages(size, rows, reply) => {
                answer(reply, self.resize_pages(size, &rows).await)
            }
            BrowseCommand::GotoRow(row, reply) => answer(reply, self.goto_row(row).await),
            BrowseCommand::ApplyFilter(filter, order, reply) => {
                answer(reply, self.apply_filter(&filter, &order).await)
            }
            BrowseCommand::EditCell(edit, reply) => answer(reply, self.edit_cell(edit).await),
            BrowseCommand::Submit(row, reply) => answer(reply, self.submit(row).await),
            BrowseCommand::Revert(reply) => answer(reply, self.revert().await),
            BrowseCommand::Stage(staging, reply) => answer(reply, self.stage(staging).await),
            BrowseCommand::Preview(reply) => answer(reply, self.preview().await),
            BrowseCommand::CountRows(reply) => answer(reply, self.count_rows().await),
            BrowseCommand::Export(export, reply) => answer(reply, self.export_table(export).await),
            BrowseCommand::StopCount => self.stop_grid(),
            BrowseCommand::RunAction(confirmation, reply) => {
                answer(reply, self.run_action(confirmation).await)
            }
            BrowseCommand::RunScript(confirmation, reply) => {
                answer(reply, self.run_script(confirmation).await)
            }
            BrowseCommand::Reconnect => self.drop_sessions().await,
            BrowseCommand::StopAction => query::cancel(&self.action_canceller),
            BrowseCommand::GenerateDdl(engine, request, reply) => {
                answer(reply, self.generate_ddl(engine, request).await)
            }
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

    /// Opens a session, reading the password from where the source keeps it. Nothing
    /// asks for one yet: a source that would have to be asked fails instead.
    pub(super) async fn session(&self) -> Result<Box<dyn Session>, CoreError> {
        let ActiveSource { store, saved } = &self.source;
        store
            .with_password(
                saved,
                |_| None,
                async |secrets| open_session(&saved.profile, &secrets).await,
            )
            .await
    }

    pub(super) async fn explorer_session(&self) -> Result<Explorer, CoreError> {
        Ok(Explorer::new(self.session().await?))
    }

    /// The grid keeps its own: opening a table always starts another.
    async fn drop_sessions(&self) {
        *self.explorer.lock().await = None;
        *self.action_tab.lock().await = None;
        *self.ddl_session.lock().await = None;
        *self.keys.lock().await = None;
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

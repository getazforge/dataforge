//! The bridge between GPUI and the core. A Tokio runtime on its own thread owns the
//! core's objects; the UI sends it commands over a channel and awaits each answer on a
//! oneshot, so no frame ever waits on the network.
//!
//! Each data source has a [`Backend`] of its own, and [`Sources`] has them all. A panel
//! holds the backend of the source it shows, so what it sends cannot reach another one.
//!
//! For each source the explorer, the table grid and every console own a session, as the
//! core requires: a long query never holds up browsing or another console, and Stop
//! reaches the server while the query is still running. The explorer's confirmed actions
//! run on a session of their own too.

mod action;
mod command;
mod completion;
mod copy;
mod ddl;
mod export;
mod grid;
mod import;
mod keys;
mod lookups;
mod password;
#[cfg(test)]
mod password_tests;
mod query;
mod source;
mod sources;
#[cfg(test)]
mod sources_tests;
mod staging;
#[cfg(test)]
mod staging_tests;
mod stop;
#[cfg(test)]
pub(crate) mod tests;
mod worker;

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use df_core::connection::Exposure;
use df_core::{Confirmation, CoreError, ScriptConfirmation};
use df_driver_api::{Engine, ErrorKind, SchemaObjects, TableDefinition, TableDetails};
use tokio::sync::{Notify, mpsc, oneshot};

use command::Reply;
pub use command::{BrowseCommand, Command};
pub use copy::{CompareRequest, CopyRequest, Lent};
pub use ddl::DdlRequest;
pub use export::{COPY_LIMIT, Export, ExportText, PREVIEW_ROWS};
pub use grid::{CellEdit, Edited, Failure, Page, SubmitFrom, Submitted, TableRows};
pub use import::Import;
pub use keys::{KeyAt, KeySearch};
pub use lookups::{DocumentRequest, Documentation, ListedSchemas};
pub use password::PasswordRequest;
pub use query::{Plan, PlanReport, QueryCommand, RunReport, TxReport, TxRequest};
pub use source::{ActiveSource, DataSource, SourceKey, profile_store};
pub use sources::{SourceEvent, Sources};
pub use staging::{Changed, NewRow, Original, Place, RowAt, Staging};
use worker::{Core, answer, get_or_open};

/// Rows the table grid reads per page, until another size is chosen.
const PAGE_SIZE: usize = 200;

fn default_page_size() -> Arc<AtomicUsize> {
    Arc::new(AtomicUsize::new(PAGE_SIZE))
}

/// Rows the table grid reads per page, one choice for every source.
#[derive(Clone, Debug)]
struct PageSizes {
    /// As the cores have it.
    size: Arc<AtomicUsize>,
    /// The setting `size` last followed.
    setting: Arc<AtomicUsize>,
}

impl Default for PageSizes {
    fn default() -> Self {
        Self {
            size: default_page_size(),
            setting: default_page_size(),
        }
    }
}

/// What the UI knows of a source, shared by every handle on it.
#[derive(Debug)]
struct Known {
    source: DataSource,
    /// Why nothing can be asked of it.
    refused: Option<String>,
}

/// The UI's handle on the core of one data source; cheap to clone into each panel. It
/// stays on its source through renames, and refuses every request once that is removed.
#[derive(Clone, Debug)]
pub struct Backend {
    key: SourceKey,
    commands: mpsc::UnboundedSender<Command>,
    known: Rc<RefCell<Known>>,
    pages: PageSizes,
    /// Told when a request finds the server gone.
    lost: Arc<Notify>,
}

/// Whether both are the same data source.
impl PartialEq for Backend {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for Backend {}

impl Backend {
    fn new(
        key: SourceKey,
        source: DataSource,
        commands: mpsc::UnboundedSender<Command>,
        pages: PageSizes,
    ) -> Self {
        Self {
            key,
            commands,
            known: Rc::new(RefCell::new(Known {
                source,
                refused: None,
            })),
            pages,
            lost: Arc::default(),
        }
    }

    /// A handle on no source, which says `why` to every request. `name` is that of the
    /// source it stands for, if any.
    pub fn refusing(name: String, why: &str) -> Self {
        // Without a core nothing is ever read: the engine only says how a text is taken
        // until a dialect is chosen for it.
        let source = DataSource {
            name,
            engine: Engine::Postgres,
            database: String::new(),
            exposure: None,
        };
        let (commands, _) = mpsc::unbounded_channel();
        let backend = Self::new(SourceKey::next(), source, commands, PageSizes::default());
        backend.known.borrow_mut().refused = Some(why.to_owned());
        backend
    }

    pub fn key(&self) -> SourceKey {
        self.key
    }

    /// Takes the source as it is saved now, for the sessions opened from here on.
    fn take(&self, source: ActiveSource) {
        self.known.borrow_mut().source = DataSource::from(&source.saved);
        self.send(Command::Take(Box::new(source)));
    }

    /// Ends the sessions of a source that is no longer saved, for good.
    fn remove(&self) {
        self.end_sessions();
        let mut known = self.known.borrow_mut();
        known.refused = Some(format!("Data source {} was removed", known.source.name));
    }

    fn end_sessions(&self) {
        self.send(Command::EndSessions);
    }

    pub fn page_size(&self) -> usize {
        self.pages.size.load(Ordering::Relaxed)
    }

    /// The page size of the next table: `setting` when it has changed, and otherwise the
    /// size chosen since.
    pub fn follow_page_size(&self, setting: usize) -> usize {
        if self.pages.setting.swap(setting, Ordering::Relaxed) != setting {
            self.pages.size.store(setting, Ordering::Relaxed);
        }
        self.page_size()
    }

    /// The source, or why nothing can be asked of it.
    pub fn source(&self) -> Result<DataSource, String> {
        let known = self.known.borrow();
        match &known.refused {
            Some(why) => Err(why.clone()),
            None => Ok(known.source.clone()),
        }
    }

    /// The source's name, also once it is removed; empty for a handle on none.
    pub fn source_name(&self) -> String {
        self.known.borrow().source.name.clone()
    }

    pub fn engine(&self) -> Engine {
        self.known.borrow().source.engine
    }

    pub fn exposure(&self) -> Option<Exposure> {
        self.known.borrow().source.exposure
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
        Self::fake_as(SourceKey::default(), "fixture", engine)
    }

    /// [`Self::fake`] for a test with several sources.
    #[cfg(test)]
    pub fn fake_as(
        key: SourceKey,
        name: &str,
        engine: Engine,
    ) -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (commands, receiver) = mpsc::unbounded_channel();
        let source = DataSource {
            name: name.to_owned(),
            engine,
            database: "shop".to_owned(),
            exposure: None,
        };
        let backend = Self::new(key, source, commands, PageSizes::default());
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

    /// The types the schema declares, ready to type a column with. PostgreSQL only.
    pub fn types(&self, schema: &str) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
        let schema = schema.to_owned();
        self.browse(move |reply| BrowseCommand::Types(schema, reply))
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
        let sent = match self.source() {
            Ok(_) => self
                .commands
                .send(command(reply))
                .map_err(|_| "the core thread has stopped".to_owned()),
            Err(why) => Err(why),
        };
        let lost = self.lost.clone();
        async move {
            sent?;
            // Dropped with the session it was to come from.
            let answer = answer.await.map_err(|_| "Disconnected".to_owned())?;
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

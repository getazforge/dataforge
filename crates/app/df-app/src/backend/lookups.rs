//! What the explorer and the grid look up for the user: an object's documentation, what uses
//! it, the diagram of a schema, the tables that point to one, and the rows of a table that
//! have a text.

use std::sync::Arc;

use df_core::diagram::Described;
use df_core::documentation::{definition, estimated_rows};
use df_core::grid::full_text::{TextFound, TextQuery};
use df_core::grid::related::{Relation, referencing};
use df_core::usages::{Usages, usages};
use df_core::{CoreError, Diagram, Explorer, ObjectKind, ObjectPath};
use df_driver_api::{RoutineEntry, SchemaObjects, Session};

use super::{Backend, BrowseCommand, Command, Core, Opener, Reply, answer, get_or_open, query};

/// The object to document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentRequest {
    pub schema: String,
    pub kind: ObjectKind,
    pub name: String,
    pub routine: Option<RoutineEntry>,
}

/// What is worth knowing of an object at a glance.
#[derive(Clone, Debug, PartialEq)]
pub struct Documentation {
    pub definition: String,
    /// What the planner expects, of an object that keeps rows.
    pub rows: Option<f64>,
}

/// The schemas listed of a source, each with what it holds.
pub type ListedSchemas = Vec<(String, Arc<SchemaObjects>)>;

impl Backend {
    pub fn document(
        &self,
        request: DocumentRequest,
    ) -> impl Future<Output = Result<Documentation, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Document(request, reply))
    }

    /// The objects of `listed` that use `target`.
    pub fn usages(
        &self,
        target: ObjectPath,
        listed: ListedSchemas,
    ) -> impl Future<Output = Result<Usages, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Usages(target, listed, reply))
    }

    /// The tables whose foreign keys point to this one.
    pub fn referencing(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Vec<Relation>, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::Referencing(schema, table, reply))
    }

    /// The first rows of the table that have the text.
    pub fn search_text(
        &self,
        query: TextQuery,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Option<TextFound>, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::SearchText(query, schema, table, reply))
    }

    /// The tables and views of the schema and the foreign keys between them.
    pub fn diagram(&self, schema: &str) -> impl Future<Output = Result<Diagram, String>> + use<> {
        let schema = schema.to_owned();
        self.browse(move |reply| BrowseCommand::Diagram(schema, reply))
    }

    /// A table of a diagram, as it is now.
    pub fn diagram_table(
        &self,
        schema: &str,
        table: &str,
    ) -> impl Future<Output = Result<Described, String>> + use<> {
        let (schema, table) = (schema.to_owned(), table.to_owned());
        self.browse(move |reply| BrowseCommand::DiagramTable(schema, table, reply))
    }

    /// Cancels either on the server; its result reports the cancel.
    pub fn stop_search(&self) {
        self.send(Command::Browse(BrowseCommand::StopSearch));
    }
}

impl Core {
    pub(super) async fn document(
        &self,
        request: DocumentRequest,
    ) -> Result<Documentation, CoreError> {
        let DocumentRequest {
            schema,
            kind,
            name,
            routine,
        } = request;
        let definition = {
            let engine = self.config().engine;
            let mut slot = self.ddl_session.lock().await;
            let session = get_or_open(&mut slot, self.session(Opener::Definitions))
                .await?
                .as_mut();
            let routine = routine.as_ref();
            let read = definition(engine, session, &schema, &kind, &name, routine).await;
            // A lost connection would otherwise fail every later script.
            if read.is_err() {
                *slot = None;
            }
            read?
        };
        let rows = match kind {
            ObjectKind::Table | ObjectKind::Partition { .. } | ObjectKind::MaterializedView => {
                self.estimated_rows(&schema, &name).await
            }
            ObjectKind::Schema | ObjectKind::View | ObjectKind::Routine => None,
        };
        Ok(Documentation { definition, rows })
    }

    /// `None` also when the planner does not say, and while an action runs: the definition
    /// is worth showing without it.
    async fn estimated_rows(&self, schema: &str, table: &str) -> Option<f64> {
        let mut slot = self.action_tab.try_lock().ok()?;
        let tab = get_or_open(&mut slot, self.open_action_tab()).await.ok()?;
        let rows = estimated_rows(self.config().engine, tab, schema, table).await;
        if rows.is_err() {
            *slot = None;
        }
        rows.ok()?
    }

    pub(super) async fn usages(
        &self,
        target: &ObjectPath,
        listed: &ListedSchemas,
    ) -> Result<Usages, CoreError> {
        let mut slot = self.search_session.lock().await;
        let session = self.start_search(&mut slot).await?;
        let found = usages(session, target, listed).await;
        self.end_search(&mut slot, found)
    }

    /// Read on the session for the catalog: the grid's is left to the rows.
    pub(super) async fn referencing(
        &self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<Relation>, CoreError> {
        let mut slot = self.ddl_session.lock().await;
        let session = get_or_open(&mut slot, self.session(Opener::Definitions))
            .await?
            .as_mut();
        let found = referencing(session, schema, table).await;
        // A lost connection would otherwise fail every later read.
        if found.is_err() {
            *slot = None;
        }
        found
    }

    pub(super) async fn diagram(&self, schema: &str, mut reply: Reply<Diagram>) {
        // Boxed, as a session's opening is.
        let read = Box::pin(self.read_diagram(schema));
        tokio::select! {
            diagram = read => answer(reply, diagram),
            () = reply.closed() => {}
        }
    }

    pub(super) async fn read_diagram(&self, schema: &str) -> Result<Diagram, CoreError> {
        Diagram::load(&mut self.diagram_explorer().await?, schema).await
    }

    pub(super) async fn diagram_table(
        &self,
        schema: &str,
        table: String,
    ) -> Result<Described, CoreError> {
        let mut explorer = self.diagram_explorer().await?;
        Described::read(&mut explorer, schema, table, ObjectKind::Table).await
    }

    /// On a session of its own, which a large schema keeps busy for a while, and with
    /// nothing cached.
    async fn diagram_explorer(&self) -> Result<Explorer, CoreError> {
        Ok(Explorer::new(self.session(Opener::Definitions).await?))
    }

    pub(super) async fn search_text(
        &self,
        query: &TextQuery,
        schema: &str,
        table: &str,
    ) -> Result<Option<TextFound>, CoreError> {
        let mut slot = self.search_session.lock().await;
        let session = self.start_search(&mut slot).await?;
        let found = query
            .search(self.config().engine, session, schema, table)
            .await;
        self.end_search(&mut slot, found)
    }

    /// The session for searches, which can be stopped from here on.
    async fn start_search<'a>(
        &self,
        slot: &'a mut Option<Box<dyn Session>>,
    ) -> Result<&'a mut dyn Session, CoreError> {
        let session = get_or_open(slot, self.session(Opener::Search))
            .await?
            .as_mut();
        *query::lock(&self.search_running) = Some(session.canceller());
        Ok(session)
    }

    fn end_search<T>(
        &self,
        slot: &mut Option<Box<dyn Session>>,
        found: Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        *query::lock(&self.search_running) = None;
        // The next search may find another session that answers.
        if found.is_err() {
            *slot = None;
        }
        found
    }
}

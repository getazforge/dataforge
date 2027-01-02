//! A session that runs nothing, for tests of what reaches the server.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, Column, DriverError, ErrorKind, ExecOutcome, Row, RowSet, RowStream,
    SchemaDefaults, SchemaObjects, SequenceDefinition, ServerInfo, Session, TableDefinition,
    TableDetails, TypeDefinition, ViewDefinition,
};

/// Has the schemas `a`, `b` and `more_schemas`, empty unless a test fills the catalog, and records what
/// reaches it. Whatever the schema asked about, the catalog is the same.
#[derive(Debug, Default)]
pub(crate) struct Scripted {
    pub(crate) sent: Vec<String>,
    pub(crate) more_schemas: Vec<String>,
    /// The columns and keys of any table; without them describing one fails.
    pub(crate) details: Option<TableDetails>,
    pub(crate) objects: SchemaObjects,
    pub(crate) defaults: Option<SchemaDefaults>,
    /// Tables and views whose definition the driver refuses.
    pub(crate) refused: Vec<String>,
    /// The definition of each table and materialized view, by name.
    pub(crate) tables: Vec<(String, TableDefinition)>,
    pub(crate) views: Vec<ViewDefinition>,
    pub(crate) sequences: Vec<SequenceDefinition>,
    pub(crate) types: Vec<TypeDefinition>,
    /// The result a scan streams; a scan is refused without one.
    pub(crate) result: Option<(Vec<Column>, Vec<Row>)>,
    /// The rows of the next statements executed, in order; the rest return none.
    pub(crate) answers: VecDeque<RowSet>,
    pub(crate) cancelled: Arc<Cancelled>,
    pub(crate) closed: Arc<Closed>,
}

/// Whether the session's canceller was used.
#[derive(Debug, Default)]
pub(crate) struct Cancelled(pub(crate) AtomicBool);

/// Whether the session was closed from outside.
#[derive(Debug, Default)]
pub(crate) struct Closed(pub(crate) AtomicBool);

#[async_trait]
impl Closer for Closed {
    async fn close(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_closed(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl Canceller for Cancelled {
    async fn cancel(&self) -> Result<(), DriverError> {
        self.0.store(true, Ordering::Relaxed);
        Ok(())
    }
}

struct Streamed {
    columns: Vec<Column>,
    rows: std::vec::IntoIter<Row>,
}

#[async_trait]
impl RowStream for Streamed {
    fn columns(&self) -> &[Column] {
        &self.columns
    }

    async fn next_batch(&mut self, max_rows: usize) -> Result<Vec<Row>, DriverError> {
        Ok(self.rows.by_ref().take(max_rows).collect())
    }
}

#[async_trait]
impl Session for Scripted {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        _params: &[Option<df_driver_api::Param>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        Ok(match self.answers.pop_front() {
            Some(set) => ExecOutcome::Rows(set),
            None => ExecOutcome::Command { rows_affected: 0 },
        })
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        let Some((columns, rows)) = self.result.clone() else {
            return Err(not_scripted());
        };
        self.sent.push(sql.to_owned());
        let rows = rows.into_iter();
        Ok(Box::new(Streamed { columns, rows }))
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.sent.push("list schemas".to_owned());
        let mut names = vec!["a".to_owned(), "b".to_owned()];
        names.extend(self.more_schemas.iter().cloned());
        Ok(names)
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.sent.push(format!("list {schema}"));
        Ok(self.objects.clone())
    }

    async fn schema_defaults(&mut self, _: &str) -> Result<Option<SchemaDefaults>, DriverError> {
        Ok(self.defaults.clone())
    }

    async fn table_definition(
        &mut self,
        _schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        if self.refused.iter().any(|name| name == table) {
            let message = format!("the table {table} is refused");
            return Err(DriverError::new(ErrorKind::Unsupported, message));
        }
        let found = self.tables.iter().find(|(name, _)| name == table);
        Ok(found.map(|(_, definition)| definition.clone()))
    }

    async fn type_definitions(&mut self, _: &str) -> Result<Vec<TypeDefinition>, DriverError> {
        Ok(self.types.clone())
    }

    async fn sequence_definitions(
        &mut self,
        _: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        Ok(self.sequences.clone())
    }

    async fn describe_view(
        &mut self,
        _schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        if self.refused.iter().any(|name| name == view) {
            let message = format!("the view {view} is refused");
            return Err(DriverError::new(ErrorKind::Unsupported, message));
        }
        Ok(self.views.iter().find(|v| v.name == view).cloned())
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        self.details.clone().ok_or_else(not_scripted)
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.cancelled.clone()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.closed.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Err(not_scripted())
    }
}

fn not_scripted() -> DriverError {
    DriverError::new(ErrorKind::Unsupported, "not scripted")
}

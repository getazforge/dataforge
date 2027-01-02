//! A session that keeps something else for as long as it lasts, such as its tunnel.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, IndexDefinition, KeyValueStore, ReferencingKey,
    RowStream, SchemaDefaults, SchemaObjects, SequenceDefinition, ServerInfo, Session,
    TableDefinition, TableDetails, TypeDefinition, ViewDefinition,
};

#[derive(Debug)]
pub(super) struct HoldingSession<T> {
    // Declared first, so it is dropped before what it needs.
    inner: Box<dyn Session>,
    _held: T,
}

impl<T> HoldingSession<T> {
    pub(super) fn new(inner: Box<dyn Session>, held: T) -> Self {
        Self { inner, _held: held }
    }
}

// A method left to the trait's default never reaches the driver, which may override it:
// the lint makes Clippy reject one that is not forwarded here.
#[async_trait]
#[deny(clippy::missing_trait_methods)]
impl<T: fmt::Debug + Send> Session for HoldingSession<T> {
    async fn execute(&mut self, sql: &str, max_rows: usize) -> Result<ExecOutcome, DriverError> {
        self.inner.execute(sql, max_rows).await
    }

    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<df_driver_api::Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.inner.execute_with_params(sql, params, max_rows).await
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        self.inner.scan(sql).await
    }

    async fn in_transaction(&mut self) -> Result<Option<bool>, DriverError> {
        self.inner.in_transaction().await
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.inner.list_schemas().await
    }

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.inner.list_system_schemas().await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.inner.list_schema(schema).await
    }

    async fn schema_defaults(
        &mut self,
        schema: &str,
    ) -> Result<Option<SchemaDefaults>, DriverError> {
        self.inner.schema_defaults(schema).await
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        self.inner.describe_table(schema, table).await
    }

    async fn referencing_keys(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        self.inner.referencing_keys(schema, table).await
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        self.inner.table_definition(schema, table).await
    }

    async fn table_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<(String, TableDefinition)>, DriverError> {
        self.inner.table_definitions(schema).await
    }

    async fn type_definitions(&mut self, schema: &str) -> Result<Vec<TypeDefinition>, DriverError> {
        self.inner.type_definitions(schema).await
    }

    async fn sequence_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        self.inner.sequence_definitions(schema).await
    }

    async fn describe_index(
        &mut self,
        schema: &str,
        index: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        self.inner.describe_index(schema, index).await
    }

    async fn describe_view(
        &mut self,
        schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        self.inner.describe_view(schema, view).await
    }

    async fn routine_source(&mut self, signature: &str) -> Result<String, DriverError> {
        self.inner.routine_source(signature).await
    }

    fn key_value(&mut self) -> Option<&mut dyn KeyValueStore> {
        self.inner.key_value()
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.inner.canceller()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.inner.closer()
    }

    fn take_sent(&mut self) -> Vec<String> {
        self.inner.take_sent()
    }

    fn take_notices(&mut self) -> Vec<String> {
        self.inner.take_notices()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        self.inner.server_info().await
    }
}

#[cfg(test)]
mod forwarding;

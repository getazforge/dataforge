//! PostgreSQL driver on `tokio-postgres`, running in-process on the core's Tokio runtime.

mod cancel;
mod catalog;
mod close;
mod connect;
mod decode;
mod definition;
mod error;
mod execute;
mod params;
mod server_info;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, IndexDefinition, Param, ReferencingKey, RowStream,
    SchemaDefaults, SchemaObjects, SequenceDefinition, ServerInfo, Session, TableDefinition,
    TableDetails, TypeDefinition, ViewDefinition,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_postgres::Client;

pub use connect::{CLIENT_PROPERTIES, PROPERTIES, connect, connect_as, startup_options};

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub struct PgSession {
    client: Client,
    canceller: Arc<cancel::PgCanceller>,
    closer: Arc<close::PgCloser>,
    sent: Vec<String>,
    /// Filled by the connection task as the server sends them.
    notices: UnboundedReceiver<String>,
}

impl PgSession {
    /// Records `sql` as sent; every statement goes through here before reaching the server.
    fn record(&mut self, sql: &str) {
        self.sent.push(sql.to_owned());
    }
}

#[async_trait]
impl Session for PgSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.record(sql);
        execute::run(&self.client, sql, params, max_rows).await
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        self.record(sql);
        let stream = execute::scan(&self.client, sql).await?;
        Ok(Box::new(stream))
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        catalog::list_schemas(self).await
    }

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        catalog::list_system_schemas(self).await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        catalog::list_schema(self, schema).await
    }

    /// A PostgreSQL schema has neither a character set nor a collation.
    async fn schema_defaults(
        &mut self,
        _schema: &str,
    ) -> Result<Option<SchemaDefaults>, DriverError> {
        Ok(None)
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        catalog::describe_table(self, schema, table).await
    }

    async fn referencing_keys(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        catalog::referencing_keys(self, schema, table).await
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        definition::table(self, schema, table).await
    }

    async fn table_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<(String, TableDefinition)>, DriverError> {
        definition::listed_tables(self, schema).await
    }

    async fn type_definitions(&mut self, schema: &str) -> Result<Vec<TypeDefinition>, DriverError> {
        definition::types(self, schema).await
    }

    async fn sequence_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        definition::sequences(self, schema).await
    }

    async fn describe_index(
        &mut self,
        schema: &str,
        index: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        catalog::describe_index(self, schema, index).await
    }

    async fn describe_view(
        &mut self,
        schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        catalog::describe_view(self, schema, view).await
    }

    async fn routine_source(&mut self, signature: &str) -> Result<String, DriverError> {
        catalog::routine_source(self, signature).await
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.canceller.clone()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.closer.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.notices.try_recv().ok()).collect()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

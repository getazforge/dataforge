//! PostgreSQL driver on `tokio-postgres`, running in-process on the core's Tokio runtime.

mod cancel;
mod catalog;
mod connect;
mod decode;
mod error;
mod execute;
mod params;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, DriverError, ExecOutcome, RowStream, SchemaObjects, Session, TableDetails,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_postgres::Client;

pub use connect::connect;

#[derive(Debug)]
pub struct PgSession {
    client: Client,
    canceller: Arc<cancel::PgCanceller>,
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
        params: &[Option<String>],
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

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        catalog::list_schema(self, schema).await
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        catalog::describe_table(self, schema, table).await
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.canceller.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.notices.try_recv().ok()).collect()
    }
}

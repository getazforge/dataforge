//! SQL Server driver on `tiberius`, running in-process on the core's Tokio runtime.

mod cancel;
mod catalog;
mod close;
mod connect;
mod decode;
mod definition;
mod error;
mod execute;
mod link;
mod placeholders;
mod scan;
mod server_info;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, Param, ReferencingKey, RowStream, SchemaObjects,
    ServerInfo, Session, TableDefinition, TableDetails, ViewDefinition,
};

use link::{Client, Link};

pub use connect::{PROPERTIES, connect};
pub use definition::system_type;

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct MssqlSession {
    /// `None` once the session was closed or the connection lost.
    client: Option<Client>,
    /// What the canceller and the closer share with the session.
    link: Arc<Link>,
    sent: Vec<String>,
}

// The client's `Debug` dumps its receive buffer, which holds result data.
impl std::fmt::Debug for MssqlSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MssqlSession").finish_non_exhaustive()
    }
}

impl Drop for MssqlSession {
    fn drop(&mut self) {
        self.link.mark_closed();
    }
}

#[async_trait]
impl Session for MssqlSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        let statement = placeholders::rewrite(sql, params)?;
        let (client, link) = link::live(&mut self.client, &self.link)?;
        link.start_statement();
        self.sent.push(sql.to_owned());
        let work = execute::run(client, link, statement, max_rows, &mut self.sent);
        match link.unless_cancelled(work).await {
            Some(outcome) => link.settle(outcome).map_err(|e| error::locate(e, sql)),
            None => {
                cancel::stop(client, link, &mut self.sent).await;
                Err(error::cancelled())
            }
        }
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        let statement = placeholders::rewrite(sql, &[])?;
        let (client, link) = link::live(&mut self.client, &self.link)?;
        link.start_statement();
        self.sent.push(sql.to_owned());
        let stream = scan::start(client, link, &mut self.sent, statement).await?;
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

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        definition::describe(self, schema, table).await
    }

    async fn referencing_keys(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        definition::referencing_keys(self, schema, table).await
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        definition::table(self, schema, table).await
    }

    async fn describe_view(
        &mut self,
        schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        definition::view(self, schema, view).await
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.link.clone()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.link.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    /// `tiberius` drops the server's informational messages (`print`).
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

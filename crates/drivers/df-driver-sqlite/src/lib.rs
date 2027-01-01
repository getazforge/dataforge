//! SQLite driver on `rusqlite` with the bundled library. Each connection lives on a
//! thread of its own (P-03) and the async session talks to it through channels.

mod catalog;
mod connect;
mod decode;
mod definition;
mod error;
mod execute;
mod link;
mod server_info;
mod view;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, Param, ReferencingKey, RowStream, SchemaObjects,
    ServerInfo, Session, TableDefinition, TableDetails, ViewDefinition,
};

use link::Link;

pub use connect::{PROPERTIES, connect};

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub struct SqliteSession {
    /// What the canceller and the closer share with the session.
    link: Arc<Link>,
    sent: Vec<String>,
}

impl Drop for SqliteSession {
    fn drop(&mut self) {
        self.link.shut();
    }
}

#[async_trait]
impl Session for SqliteSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        let (sql, params) = (sql.to_owned(), params.to_vec());
        self.link
            .call(move |conn| execute::run(conn, &sql, &params, max_rows))
            .await
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        self.sent.push(sql.to_owned());
        let stream = execute::scan(&self.link, sql.to_owned()).await?;
        Ok(Box::new(stream))
    }

    async fn in_transaction(&mut self) -> Result<Option<bool>, DriverError> {
        let autocommit = self.link.call(|conn| Ok(conn.is_autocommit())).await?;
        Ok(Some(!autocommit))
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

    async fn describe_view(
        &mut self,
        schema: &str,
        view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        view::describe_view(self, schema, view).await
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

    /// SQLite sends no messages beside results and errors.
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

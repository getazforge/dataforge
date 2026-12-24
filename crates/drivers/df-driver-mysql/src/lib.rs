//! MySQL driver on `mysql_async`, running in-process on the core's Tokio runtime.

mod cancel;
mod catalog;
mod close;
mod connect;
mod decode;
mod definition;
mod describe;
mod error;
mod execute;
mod link;
mod server_info;
mod view;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, Param, RowStream, SchemaDefaults, SchemaObjects,
    ServerInfo, Session, TableDefinition, TableDetails, ViewDefinition,
};
use mysql_async::Conn;

use link::Link;

pub use connect::connect;

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct MySqlSession {
    /// `None` once the session was closed or the connection lost.
    conn: Option<Conn>,
    /// What the canceller and the closer share with the session.
    link: Arc<Link>,
    sent: Vec<String>,
}

// `Conn`'s own `Debug` prints its options, password included.
impl std::fmt::Debug for MySqlSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MySqlSession").finish_non_exhaustive()
    }
}

impl Drop for MySqlSession {
    fn drop(&mut self) {
        self.link.mark_closed();
    }
}

#[async_trait]
impl Session for MySqlSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        let (conn, link) = link::live(&mut self.conn, &self.link)?;
        link.start_statement();
        self.sent.push(sql.to_owned());
        let outcome = link
            .guard(execute::run(conn, sql, params, max_rows))
            .await?;
        // An interrupted `sleep()` succeeds instead of failing. A command that succeeded
        // did change the data, so it is reported as done.
        match outcome {
            ExecOutcome::Rows(_) if link.cancel_requested() => Err(error::cancelled()),
            outcome => Ok(outcome),
        }
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        let (conn, link) = link::live(&mut self.conn, &self.link)?;
        link.start_statement();
        self.sent.push(sql.to_owned());
        let stream = link.guard(execute::scan(conn, link, sql)).await?;
        Ok(Box::new(stream))
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        catalog::list_schemas(self).await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        catalog::list_schema(self, schema).await
    }

    async fn schema_defaults(
        &mut self,
        schema: &str,
    ) -> Result<Option<SchemaDefaults>, DriverError> {
        catalog::schema_defaults(self, schema).await
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        describe::describe_table(self, schema, table).await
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

    /// MySQL does not push messages: warnings have to be asked for with `show warnings`.
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

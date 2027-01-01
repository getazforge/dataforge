//! The driver of MySQL and MariaDB on `mysql_async`, running in-process on the core's Tokio runtime.

mod cancel;
mod catalog;
mod close;
mod connect;
mod decode;
mod definition;
mod describe;
mod diagnostics;
mod error;
mod execute;
mod flavor;
mod link;
mod sequence;
mod server_info;
mod view;
mod warnings;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ExecOutcome, Param, ReferencingKey, RowStream, SchemaDefaults,
    SchemaObjects, SequenceDefinition, ServerInfo, Session, TableDefinition, TableDetails,
    ViewDefinition,
};
use mysql_async::Conn;
use mysql_async::consts::StatusFlags;
use mysql_async::prelude::Queryable;

use flavor::Flavor;
use link::Link;

pub use connect::{PROPERTIES, connect};

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct MySqlSession {
    /// `None` once the session was closed or the connection lost.
    conn: Option<Conn>,
    /// What the canceller and the closer share with the session.
    link: Arc<Link>,
    flavor: Flavor,
    sent: Vec<String>,
    notices: Vec<String>,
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

impl MySqlSession {
    /// Runs one statement without queueing its warnings, as the driver's own queries do.
    pub(crate) async fn run_statement(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        let (conn, link) = link::live(&mut self.conn, &self.link)?;
        link.start_statement().await?;
        self.sent.push(sql.to_owned());
        let outcome = link
            .guard(execute::run(conn, link, sql, params, max_rows))
            .await?;
        // An interrupted `sleep()` succeeds instead of failing. A command that succeeded
        // did change the data, so it is reported as done.
        match outcome {
            ExecOutcome::Rows(_) if link.cancel_requested() => Err(error::cancelled()),
            outcome => Ok(outcome),
        }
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
        let outcome = self.run_statement(sql, params, max_rows).await?;
        // Asked now, as the next statement clears them. A statement that succeeded stays
        // so when they cannot be read.
        if let Ok(warnings) = warnings::read(self).await {
            self.notices
                .extend(warnings.iter().map(ToString::to_string));
        }
        Ok(outcome)
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        let (conn, link) = link::live(&mut self.conn, &self.link)?;
        link.start_statement().await?;
        self.sent.push(sql.to_owned());
        let stream = link.guard(execute::scan(conn, link, sql)).await?;
        Ok(Box::new(stream))
    }

    async fn in_transaction(&mut self) -> Result<Option<bool>, DriverError> {
        let (conn, link) = link::live(&mut self.conn, &self.link)?;
        // Waits for a `KILL QUERY` still on its way, which would stop the ping.
        link.start_statement().await?;
        // An error packet carries no status, so the server is pinged for one.
        link.guard(async { conn.ping().await.map_err(error::from_mysql) })
            .await?;
        Ok(conn.last_ok_packet().map(|ok| {
            ok.status_flags()
                .contains(StatusFlags::SERVER_STATUS_IN_TRANS)
        }))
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

    async fn referencing_keys(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        describe::referencing_keys(self, schema, table).await
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        definition::table(self, schema, table).await
    }

    async fn sequence_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        sequence::definitions(self, schema).await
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

    /// The warnings and notes of the statements run through [`Session::execute_with_params`],
    /// each as `Level Code: Message`. MySQL does not push them, so they are asked for after
    /// each statement that has some; [`Session::scan`] does not ask.
    fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        server_info::read(self).await
    }
}

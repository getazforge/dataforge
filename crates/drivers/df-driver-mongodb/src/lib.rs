//! The driver of MongoDB, on the official `mongodb` crate, running in-process on the core's
//! Tokio runtime.
//!
//! A statement is an expression of the MongoDB shell, read by [`df_sql::mongo`] and sent as
//! one database command. Its documents are rows, with their top-level fields as columns.

mod catalog;
mod connect;
mod error;
mod link;
mod rows;
mod running;
mod statement;
mod value;

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ErrorKind, ExecOutcome, Param, RowSet, RowStream,
    SchemaObjects, ServerInfo, Session, TableDetails,
};
use df_sql::mongo::Value;
use mongodb::bson::{Document, RawDocumentBuf};

use link::Link;
use statement::{Reply, Statement};
use value::Fields;

pub use connect::{PROPERTIES, connect, database};

/// The driver's name and version, as this build has them.
pub const NAME: &str = env!("CARGO_PKG_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
pub struct MongoSession {
    /// The connections, shared with the canceller and the closer.
    link: Arc<Link>,
    /// The database a statement is for when it names none.
    home: String,
    /// The driver is the only reader of statements, so it is what refuses to write.
    read_only: bool,
    sent: Vec<String>,
}

impl Drop for MongoSession {
    fn drop(&mut self) {
        if let Some(client) = self.link.disconnect() {
            link::shut_down(client);
        }
    }
}

impl MongoSession {
    /// Sends one command of the driver's own.
    pub(crate) async fn command(
        &mut self,
        database: &str,
        command: Document,
    ) -> Result<RawDocumentBuf, DriverError> {
        self.sent.push(value::command_text(database, &command));
        self.link.command(database, command).await
    }

    /// Sends one command of the driver's own, and reads up to `max` documents of its cursor.
    pub(crate) async fn documents(
        &mut self,
        database: &str,
        command: Document,
        max: usize,
    ) -> Result<Vec<Fields>, DriverError> {
        self.sent.push(value::command_text(database, &command));
        self.link.documents(database, command, max).await
    }

    async fn run(&self, statement: Statement, max_rows: usize) -> Result<ExecOutcome, DriverError> {
        let database = statement.database.as_deref().unwrap_or(&self.home);
        let command = statement.command;
        let rows: RowSet = match statement.reply {
            Reply::Documents => {
                // One more than is shown tells that there are more.
                let max = max_rows.saturating_add(1);
                let documents = self.link.documents(database, command, max).await?;
                rows::from_documents(documents, max_rows)
            }
            Reply::Names => {
                let entries = self.link.documents(database, command, usize::MAX).await?;
                let names = catalog::names(entries).into_iter().map(Value::String);
                rows::one_column("name", names.collect(), max_rows)
            }
            Reply::Values { field } => {
                let reply = self.link.command(database, command).await?;
                rows::one_column(&field, value::distinct(&reply)?, max_rows)
            }
            Reply::Count => {
                let reply = self.link.command(database, command).await?;
                let count = value::count(&reply)?;
                rows::one_column("count", vec![Value::Long(count)], max_rows)
            }
            Reply::Changed => {
                let reply = self.link.command(database, command).await?;
                let rows_affected = value::count(&reply)?.unsigned_abs();
                return Ok(ExecOutcome::Command { rows_affected });
            }
            Reply::Done => {
                self.link.command(database, command).await?;
                return Ok(ExecOutcome::Command { rows_affected: 0 });
            }
        };
        Ok(ExecOutcome::Rows(rows))
    }
}

#[async_trait]
impl Session for MongoSession {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        if !params.is_empty() {
            return Err(unsupported("parameters are not supported by MongoDB"));
        }
        let statement = Statement::parse(sql, max_rows, self.read_only)?;
        self.sent.push(sql.to_owned());
        self.run(statement, max_rows).await
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(unsupported(
            "documents cannot be read in batches: their columns are known only at the end",
        ))
    }

    /// The databases of the server, with the session's own even when it holds nothing yet.
    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        catalog::databases(self).await
    }

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        catalog::system_databases(self).await
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        catalog::collections(self, schema).await
    }

    /// A collection declares no fields, so its columns are those of a sample.
    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        catalog::describe(self, schema, table).await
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

    /// MongoDB sends no messages beside its replies.
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        catalog::server_info(self).await
    }
}

fn unsupported(what: &str) -> DriverError {
    DriverError::new(ErrorKind::Unsupported, what)
}

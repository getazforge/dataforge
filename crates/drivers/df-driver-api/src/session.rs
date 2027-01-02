use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;

use crate::{
    Column, DriverError, ErrorKind, ExecOutcome, IndexDefinition, KeyValueStore, Param,
    ReferencingKey, Row, SchemaDefaults, SchemaObjects, SequenceDefinition, TableDefinition,
    TableDetails, TypeDefinition, ViewDefinition,
};

/// One open connection. Statements on a session run one at a time; the core owns the
/// session and serialises access to it.
#[async_trait]
pub trait Session: Send + fmt::Debug {
    /// Runs one statement. A row-returning statement stops after `max_rows` rows and
    /// sets [`RowSet::has_more`](crate::RowSet::has_more) if the server had more.
    async fn execute(&mut self, sql: &str, max_rows: usize) -> Result<ExecOutcome, DriverError> {
        self.execute_with_params(sql, &[], max_rows).await
    }

    /// Runs one statement with its placeholders bound to `params`, in order. Values go
    /// to the server separately from the statement, so a value is never read as SQL.
    /// The server parses text as its placeholder's type and takes bytes as they are.
    /// `None` is NULL.
    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<Param>],
        max_rows: usize,
    ) -> Result<ExecOutcome, DriverError>;

    /// Starts a row-returning statement whose rows are read on demand, so a result of
    /// any size passes through in bounded memory. The stream borrows the session: no
    /// other statement runs until it is dropped.
    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError>;

    /// Whether a transaction is open, as the server or the library has it now: after a
    /// statement fails, some engines keep it and some of their errors end it. Runs no
    /// statement. `None` where the driver cannot tell.
    async fn in_transaction(&mut self) -> Result<Option<bool>, DriverError> {
        Ok(None)
    }

    /// Names of the schemas a user browses, without the server's own system schemas.
    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError>;

    /// Names of the server's own schemas that a user may ask to browse too. Its
    /// internal storage and temporary schemas are never among them.
    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        Ok(Vec::new())
    }

    /// Names of the objects in `schema`, without column or source details.
    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError>;

    /// `None` when there is no such schema, or when the engine's schemas have no
    /// character set of their own.
    async fn schema_defaults(
        &mut self,
        _schema: &str,
    ) -> Result<Option<SchemaDefaults>, DriverError> {
        Err(unsupported("schema defaults"))
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError>;

    /// The foreign keys of any table that point to this one, by schema, table and name.
    /// None on an engine without foreign keys.
    async fn referencing_keys(
        &mut self,
        _schema: &str,
        _table: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        Ok(Vec::new())
    }

    /// What DDL generation reads about one table; `None` when there is no such table.
    async fn table_definition(
        &mut self,
        _schema: &str,
        _table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        Err(unsupported("table definitions"))
    }

    /// The name and definition of each table that [`list_schema`](Self::list_schema)
    /// lists by itself, in its order; the partitions listed under a table are not read.
    /// A driver overrides it to read them at once, with the same result.
    async fn table_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<(String, TableDefinition)>, DriverError> {
        let mut definitions = Vec::new();
        for entry in self.list_schema(schema).await?.tables {
            if let Some(definition) = self.table_definition(schema, &entry.name).await? {
                definitions.push((entry.name, definition));
            }
        }
        Ok(definitions)
    }

    /// The domains, composite types and enums of `schema`, by name.
    async fn type_definitions(
        &mut self,
        _schema: &str,
    ) -> Result<Vec<TypeDefinition>, DriverError> {
        Err(unsupported("type definitions"))
    }

    /// The sequences of `schema`, by name, without those that the definition of an
    /// identity or serial column already creates.
    async fn sequence_definitions(
        &mut self,
        _schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        Err(unsupported("sequence definitions"))
    }

    /// `None` when `schema` has no index of that name.
    async fn describe_index(
        &mut self,
        _schema: &str,
        _index: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        Err(unsupported("index definitions"))
    }

    /// `None` when `schema` has no view or materialized view of that name.
    async fn describe_view(
        &mut self,
        _schema: &str,
        _view: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        Err(unsupported("view definitions"))
    }

    /// The statement that recreates a function or procedure, named by its signature,
    /// such as `schema.name(integer)`.
    async fn routine_source(&mut self, _signature: &str) -> Result<String, DriverError> {
        Err(unsupported("routine source"))
    }

    /// The session as a store of keys; `None` on an engine with tables.
    fn key_value(&mut self) -> Option<&mut dyn KeyValueStore> {
        None
    }

    /// Cancels whatever the session is running; usable while `execute` is awaited.
    fn canceller(&self) -> Arc<dyn Canceller>;

    /// Ends the session from outside; usable while the session is busy or owned
    /// elsewhere, which is how a data source is disconnected.
    fn closer(&self) -> Arc<dyn Closer>;

    /// Every statement sent to the server since the last call, user and catalog
    /// statements alike, in order.
    fn take_sent(&mut self) -> Vec<String>;

    /// Messages the server sent while running statements (PostgreSQL `NOTICE`,
    /// `WARNING`, `INFO`) since the last call, in order, as their text.
    fn take_notices(&mut self) -> Vec<String>;

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError>;
}

fn unsupported(what: &str) -> DriverError {
    DriverError::new(
        ErrorKind::Unsupported,
        format!("{what} are not supported by this driver"),
    )
}

/// What the server says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    /// Product name, such as `PostgreSQL`.
    pub product: String,
    pub version: String,
}

/// The rows of a running statement. The server sends the next rows only as they are
/// asked for: network buffers are the only rows held beyond the current batch.
#[async_trait]
pub trait RowStream: Send {
    fn columns(&self) -> &[Column];

    /// Up to `max` further rows; an empty batch means the result is exhausted.
    async fn next_batch(&mut self, max: usize) -> Result<Vec<Row>, DriverError>;
}

#[async_trait]
pub trait Canceller: Send + Sync + fmt::Debug {
    async fn cancel(&self) -> Result<(), DriverError>;
}

#[async_trait]
pub trait Closer: Send + Sync + fmt::Debug {
    /// Stops whatever the session is running and drops its connection; the server rolls
    /// back an open transaction. Later statements on the session fail.
    async fn close(&self);

    /// Whether the connection is gone, closed here or lost.
    fn is_closed(&self) -> bool;
}

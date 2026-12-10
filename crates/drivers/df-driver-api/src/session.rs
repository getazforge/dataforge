use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;

use crate::{DriverError, ExecOutcome, SchemaObjects, TableDetails};

/// One open connection. Statements on a session run one at a time; the core owns the
/// session and serialises access to it.
#[async_trait]
pub trait Session: Send + fmt::Debug {
    /// Runs one statement. A row-returning statement stops after `max_rows` rows and
    /// sets [`RowSet::has_more`](crate::RowSet::has_more) if the server had more.
    async fn execute(&mut self, sql: &str, max_rows: usize) -> Result<ExecOutcome, DriverError>;

    /// Names of the objects in `schema`, without column or source details.
    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError>;

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError>;

    /// Cancels whatever the session is running; usable while `execute` is awaited.
    fn canceller(&self) -> Arc<dyn Canceller>;

    /// Every statement sent to the server since the last call, user and catalog
    /// statements alike, in order.
    fn take_sent(&mut self) -> Vec<String>;
}

#[async_trait]
pub trait Canceller: Send + Sync + fmt::Debug {
    async fn cancel(&self) -> Result<(), DriverError>;
}

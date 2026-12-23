//! A session that runs nothing, for tests of what reaches the server.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ErrorKind, ExecOutcome, RowStream, SchemaObjects, ServerInfo,
    Session, TableDetails,
};

/// Has the schemas `a` and `b`, both empty, and records what reaches it.
#[derive(Debug, Default)]
pub(crate) struct Scripted {
    pub(crate) sent: Vec<String>,
}

#[async_trait]
impl Session for Scripted {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        _params: &[Option<String>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        Ok(ExecOutcome::Command { rows_affected: 0 })
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(not_scripted())
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.sent.push("list schemas".to_owned());
        Ok(vec!["a".to_owned(), "b".to_owned()])
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.sent.push(format!("list {schema}"));
        Ok(SchemaObjects::default())
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        Err(not_scripted())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        unimplemented!("the tests never cancels")
    }

    fn closer(&self) -> Arc<dyn Closer> {
        unimplemented!("the tests never closes")
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Err(not_scripted())
    }
}

fn not_scripted() -> DriverError {
    DriverError::new(ErrorKind::Unsupported, "not scripted")
}

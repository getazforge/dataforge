//! What comparing sends, against a scripted session.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ErrorKind, ExecOutcome, RowStream, SchemaObjects, ServerInfo,
    Session, TableDetails,
};

use super::compare_schemas;
use crate::{CoreError, TxState};

/// Has the schemas `a` and `b`, both empty, and records what reaches it.
#[derive(Debug, Default)]
struct Scripted {
    sent: Vec<String>,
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
        unimplemented!("comparing never cancels")
    }

    fn closer(&self) -> Arc<dyn Closer> {
        unimplemented!("comparing never closes")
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

#[tokio::test]
async fn an_open_transaction_is_refused_before_anything_is_sent() {
    for state in [TxState::InTransaction, TxState::Failed] {
        let mut session = Scripted::default();
        let refused = compare_schemas(&mut session, state, "a", "b").await;
        assert!(
            matches!(refused, Err(CoreError::CompareInTransaction)),
            "{state:?}: {refused:?}"
        );
        assert!(session.sent.is_empty(), "{state:?}: {:?}", session.sent);
    }
}

#[tokio::test]
async fn schemas_are_read_in_a_transaction_that_is_rolled_back() {
    let mut session = Scripted::default();
    compare_schemas(&mut session, TxState::Idle, "a", "b")
        .await
        .expect("both schemas exist");
    assert_eq!(
        session.sent,
        [
            "list schemas",
            "begin read only",
            "set local search_path to pg_catalog",
            "list a",
            "list b",
            "rollback",
        ]
    );
}

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, ConnectionConfig, DriverError, Engine, ErrorKind, ExecOutcome, RowStream,
    SchemaObjects, ServerInfo, Session, SslMode, TableDetails,
};

use super::*;
use crate::{ParamValues, TxMode};

/// Accepts every statement and has the schemas `sales` and `Order Data`.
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

    async fn scan(&mut self, _: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(unscripted())
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        Ok(vec!["Order Data".to_owned(), "sales".to_owned()])
    }

    async fn list_schema(&mut self, _: &str) -> Result<SchemaObjects, DriverError> {
        Err(unscripted())
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        Err(unscripted())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(Inert)
    }

    fn closer(&self) -> Arc<dyn Closer> {
        Arc::new(Inert)
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Err(unscripted())
    }
}

fn unscripted() -> DriverError {
    DriverError::new(ErrorKind::Unsupported, "not scripted")
}

#[derive(Debug)]
struct Inert;

#[async_trait]
impl Canceller for Inert {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait]
impl Closer for Inert {
    async fn close(&self) {}

    fn is_closed(&self) -> bool {
        false
    }
}

fn tab(mode: TxMode) -> QueryTab {
    let config = ConnectionConfig {
        name: "scripted".to_owned(),
        engine: Engine::Postgres,
        host: String::new(),
        host_addr: None,
        port: 0,
        user: None,
        database: String::new(),
        read_only: false,
        ssl_mode: SslMode::Disable,
    };
    QueryTab::new(Box::new(Scripted::default()), &config, mode)
}

#[tokio::test]
async fn switches_only_to_a_known_schema() {
    // The schema asked for, and the statement sent when it exists.
    let cases = [
        ("sales", Some("set search_path to sales")),
        ("Order Data", Some("set search_path to \"Order Data\"")),
        ("Sales", None),
        ("sales; drop table t", None),
    ];
    for (schema, sent) in cases {
        let mut tab = tab(TxMode::Manual);
        let switched = tab.switch_schema(schema).await;
        match sent {
            Some(_) => assert!(switched.is_ok(), "{schema}"),
            None => assert!(
                matches!(switched, Err(CoreError::UnknownSchema(_))),
                "{schema}"
            ),
        }
        assert_eq!(tab.current_schema(), sent.map(|_| schema), "{schema}");
        assert_eq!(tab.take_sent(), Vec::from_iter(sent), "{schema}");
        // In manual mode the switch must not leave a transaction behind.
        assert!(!tab.tx_state().is_open(), "{schema}");
    }
}

#[tokio::test]
async fn refuses_to_switch_inside_a_transaction() {
    let mut tab = tab(TxMode::Manual);
    tab.switch_schema("sales")
        .await
        .expect("no transaction yet");
    tab.run_statement("select 1", &ParamValues::new()).await;
    tab.take_sent();

    let refused = tab.switch_schema("Order Data").await;
    assert!(matches!(refused, Err(CoreError::SchemaSwitchInTransaction)));
    assert_eq!(tab.current_schema(), Some("sales"));
    assert!(tab.take_sent().is_empty());

    tab.rollback().await.expect("scripted rollback");
    assert!(tab.switch_schema("Order Data").await.is_ok());
}

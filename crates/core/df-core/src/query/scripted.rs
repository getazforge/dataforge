//! A tab on a session that runs nothing and fails the statements a test names, those
//! that start with `exec` with error 266.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, ConnectionConfig, DriverError, Engine, ErrorKind, ExecOutcome, RowSet,
    RowStream, SchemaObjects, ServerInfo, Session, SslMode, TableDetails,
};

use super::{QueryTab, TxMode};

/// Has the schemas `sales` and `Order Data`, and says it is in the latter.
#[derive(Debug)]
struct Scripted {
    sent: Vec<String>,
    failing: &'static [&'static str],
    /// What `select xact_state()` answers.
    xact_state: Option<&'static str>,
}

#[async_trait]
impl Session for Scripted {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        _params: &[Option<df_driver_api::Param>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        if self.failing.contains(&sql) {
            let mut refused = DriverError::new(ErrorKind::Server, "refused");
            // As SQL Server does when a procedure returns with another transaction count.
            refused.code = sql.starts_with("exec").then(|| "266".to_owned());
            return Err(refused);
        }
        if let Some(state) = self.xact_state
            && sql == "select xact_state()"
        {
            return Ok(ExecOutcome::Rows(RowSet {
                rows: vec![vec![Some(state.to_owned())]],
                ..RowSet::default()
            }));
        }
        if sql == "select database()" {
            return Ok(ExecOutcome::Rows(RowSet {
                rows: vec![vec![Some("Order Data".to_owned())]],
                ..RowSet::default()
            }));
        }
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

pub(super) fn scripted_tab(
    engine: Engine,
    mode: TxMode,
    failing: &'static [&'static str],
) -> QueryTab {
    tab(engine, mode, failing, None)
}

/// A SQL Server tab whose server reports `state` when asked for its transaction.
pub(super) fn tab_reporting(
    mode: TxMode,
    state: &'static str,
    failing: &'static [&'static str],
) -> QueryTab {
    tab(Engine::SqlServer, mode, failing, Some(state))
}

fn tab(
    engine: Engine,
    mode: TxMode,
    failing: &'static [&'static str],
    xact_state: Option<&'static str>,
) -> QueryTab {
    let config = ConnectionConfig {
        name: "scripted".to_owned(),
        engine,
        host: String::new(),
        host_addr: None,
        port: 0,
        user: None,
        database: String::new(),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let session = Scripted {
        sent: Vec::new(),
        failing,
        xact_state,
    };
    QueryTab::new(Box::new(session), &config, mode)
}

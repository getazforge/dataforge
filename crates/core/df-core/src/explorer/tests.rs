//! The top level against a session with fixed schema names.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, DriverError, ErrorKind, ExecOutcome, RowStream, SchemaObjects, ServerInfo,
    Session, TableDetails,
};

use super::Explorer;

/// Has the user schema `public`, and `system` as its system schemas. The explorer's
/// top level needs nothing else.
#[derive(Debug)]
struct Schemas {
    system: &'static [&'static str],
}

fn unused<T>() -> Result<T, DriverError> {
    Err(DriverError::new(ErrorKind::Unsupported, "not scripted"))
}

#[async_trait]
impl Session for Schemas {
    async fn execute_with_params(
        &mut self,
        _sql: &str,
        _params: &[Option<df_driver_api::Param>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        unused()
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        unused()
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        Ok(vec!["public".to_owned()])
    }

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        Ok(self.system.iter().map(|s| (*s).to_owned()).collect())
    }

    async fn list_schema(&mut self, _schema: &str) -> Result<SchemaObjects, DriverError> {
        unused()
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        unused()
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        unreachable!("listing schemas cancels nothing")
    }

    fn closer(&self) -> Arc<dyn Closer> {
        unreachable!("listing schemas closes nothing")
    }

    fn take_sent(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        unused()
    }
}

#[tokio::test]
async fn system_schemas_are_listed_only_while_enabled() {
    // (system schemas of the engine, option changes in order, expected top level)
    type Row = (
        &'static [&'static str],
        &'static [bool],
        &'static [&'static str],
    );
    let table: [Row; 4] = [
        (&["pg_catalog"], &[], &["public"]),
        (&["pg_catalog"], &[true], &["public", "pg_catalog"]),
        (&["pg_catalog"], &[true, false], &["public"]),
        (&[], &[true], &["public"]),
    ];
    for (system, changes, expected) in table {
        let mut explorer = Explorer::new(Box::new(Schemas { system }));
        // Listed once before and between changes, so a stale cache would show.
        explorer.cached_schemas().await.unwrap();
        for &show in changes {
            explorer.show_system_schemas(show);
            explorer.cached_schemas().await.unwrap();
        }
        assert_eq!(
            explorer.cached_schemas().await.unwrap(),
            expected,
            "{system:?} {changes:?}"
        );
        assert_eq!(explorer.schemas().await.unwrap(), expected);
    }
}

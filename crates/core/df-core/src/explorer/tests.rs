//! The explorer against a session with fixed schema names and one table.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, ColumnInfo, DriverError, ErrorKind, ExecOutcome, RowStream, SchemaObjects,
    ServerInfo, Session, TableDetails,
};

use super::Explorer;

/// Has the user schema `public`, and `system` as its system schemas. Every table has one
/// column, named after how many tables were described before it.
#[derive(Debug, Default)]
struct Schemas {
    system: &'static [&'static str],
    described: usize,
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
        Ok(SchemaObjects::default())
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        let column = ColumnInfo {
            name: self.described.to_string(),
            type_name: "text".to_owned(),
            nullable: true,
            enum_labels: Vec::new(),
        };
        self.described += 1;
        Ok(TableDetails {
            columns: vec![column],
            ..TableDetails::default()
        })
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
        let mut explorer = Explorer::new(Box::new(Schemas {
            system,
            ..Schemas::default()
        }));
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

#[tokio::test]
async fn a_tables_details_are_read_once_until_its_schema_is_refreshed() {
    let mut explorer = Explorer::new(Box::new(Schemas::default()));
    // (whether the schema is refreshed first, table, the column it then has)
    let reads = [
        (false, "a", "0"),
        (false, "a", "0"),
        (false, "b", "1"),
        (true, "a", "2"),
        (false, "a", "2"),
        (false, "b", "3"),
    ];
    for (refreshed, table, column) in reads {
        if refreshed {
            explorer.refresh("public").await.unwrap();
        }
        let details = explorer.table("public", table).await.unwrap();
        assert_eq!(details.columns[0].name, column, "{table}");
    }
}

use df_driver_api::{ErrorKind, HashFieldEdit, KeyPage, KeyValue};

use super::*;

/// Answers every call with its own name and arguments, which no default does.
#[derive(Debug)]
struct Echo(Arc<Handle>);

#[derive(Debug)]
struct Handle;

#[async_trait]
impl Canceller for Handle {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait]
impl Closer for Handle {
    async fn close(&self) {}

    fn is_closed(&self) -> bool {
        false
    }
}

fn echo<T>(call: impl Into<String>) -> Result<T, DriverError> {
    Err(DriverError::new(ErrorKind::Unsupported, call.into()))
}

#[async_trait]
impl KeyValueStore for Echo {
    async fn scan_keys(
        &mut self,
        database: &str,
        pattern: &str,
        cursor: u64,
        count: usize,
    ) -> Result<KeyPage, DriverError> {
        echo(format!("scan_keys {database} {pattern} {cursor} {count}"))
    }

    async fn read_key(
        &mut self,
        _database: &str,
        _key: &[u8],
        _max_items: usize,
    ) -> Result<Option<KeyValue>, DriverError> {
        echo("read_key")
    }

    async fn set_hash_field(
        &mut self,
        _database: &str,
        _key: &[u8],
        _edit: &HashFieldEdit,
    ) -> Result<bool, DriverError> {
        echo("set_hash_field")
    }
}

#[async_trait]
#[deny(clippy::missing_trait_methods)]
impl Session for Echo {
    async fn execute(&mut self, sql: &str, max: usize) -> Result<ExecOutcome, DriverError> {
        echo(format!("execute {sql} {max}"))
    }

    async fn execute_with_params(
        &mut self,
        sql: &str,
        params: &[Option<df_driver_api::Param>],
        max: usize,
    ) -> Result<ExecOutcome, DriverError> {
        echo(format!("execute_with_params {sql} {params:?} {max}"))
    }

    async fn scan(&mut self, sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        echo(format!("scan {sql}"))
    }

    async fn in_transaction(&mut self) -> Result<Option<bool>, DriverError> {
        echo("in_transaction")
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        echo("list_schemas")
    }

    async fn list_system_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        echo("list_system_schemas")
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        echo(format!("list_schema {schema}"))
    }

    async fn schema_defaults(&mut self, s: &str) -> Result<Option<SchemaDefaults>, DriverError> {
        echo(format!("schema_defaults {s}"))
    }

    async fn describe_table(&mut self, s: &str, t: &str) -> Result<TableDetails, DriverError> {
        echo(format!("describe_table {s} {t}"))
    }

    async fn referencing_keys(
        &mut self,
        s: &str,
        t: &str,
    ) -> Result<Vec<ReferencingKey>, DriverError> {
        echo(format!("referencing_keys {s} {t}"))
    }

    async fn table_definition(
        &mut self,
        s: &str,
        t: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        echo(format!("table_definition {s} {t}"))
    }

    async fn table_definitions(
        &mut self,
        s: &str,
    ) -> Result<Vec<(String, TableDefinition)>, DriverError> {
        echo(format!("table_definitions {s}"))
    }

    async fn type_definitions(&mut self, s: &str) -> Result<Vec<TypeDefinition>, DriverError> {
        echo(format!("type_definitions {s}"))
    }

    async fn sequence_definitions(
        &mut self,
        s: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        echo(format!("sequence_definitions {s}"))
    }

    async fn describe_index(
        &mut self,
        s: &str,
        i: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        echo(format!("describe_index {s} {i}"))
    }

    async fn describe_view(
        &mut self,
        s: &str,
        v: &str,
    ) -> Result<Option<ViewDefinition>, DriverError> {
        echo(format!("describe_view {s} {v}"))
    }

    async fn routine_source(&mut self, signature: &str) -> Result<String, DriverError> {
        echo(format!("routine_source {signature}"))
    }

    fn key_value(&mut self) -> Option<&mut dyn KeyValueStore> {
        Some(self)
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.0.clone()
    }

    fn closer(&self) -> Arc<dyn Closer> {
        self.0.clone()
    }

    fn take_sent(&mut self) -> Vec<String> {
        vec!["take_sent".to_owned()]
    }

    fn take_notices(&mut self) -> Vec<String> {
        vec!["take_notices".to_owned()]
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        echo("server_info")
    }
}

#[track_caller]
fn reached<T>(result: Result<T, DriverError>, call: &str) {
    assert_eq!(result.err().map(|e| e.message), Some(call.to_owned()));
}

#[tokio::test]
async fn every_call_reaches_the_session_behind() {
    let handle = Arc::new(Handle);
    let mut s = HoldingSession::new(Box::new(Echo(handle.clone())), ());

    reached(s.execute("q", 1).await, "execute q 1");
    reached(
        s.execute_with_params("q", &[None], 2).await,
        "execute_with_params q [None] 2",
    );
    reached(s.scan("q").await, "scan q");
    reached(s.in_transaction().await, "in_transaction");
    reached(s.list_schemas().await, "list_schemas");
    reached(s.list_system_schemas().await, "list_system_schemas");
    reached(s.list_schema("a").await, "list_schema a");
    reached(s.describe_table("a", "t").await, "describe_table a t");
    reached(s.referencing_keys("a", "t").await, "referencing_keys a t");
    reached(s.schema_defaults("a").await, "schema_defaults a");
    reached(s.table_definition("a", "t").await, "table_definition a t");
    reached(s.table_definitions("a").await, "table_definitions a");
    reached(s.type_definitions("a").await, "type_definitions a");
    reached(s.sequence_definitions("a").await, "sequence_definitions a");
    reached(s.describe_index("a", "i").await, "describe_index a i");
    reached(s.describe_view("a", "v").await, "describe_view a v");
    reached(s.routine_source("a.f()").await, "routine_source a.f()");
    reached(s.server_info().await, "server_info");
    let store = s.key_value().expect("the session behind has keys");
    let scan = store.scan_keys("0", "*", 7, 1).await;
    reached(scan, "scan_keys 0 * 7 1");
    assert_eq!(s.take_sent(), ["take_sent"]);
    assert_eq!(s.take_notices(), ["take_notices"]);
    // Each is the inner session's own handle, not a new one.
    let inner = Arc::as_ptr(&handle).cast::<()>();
    assert_eq!(Arc::as_ptr(&s.canceller()).cast::<()>(), inner);
    assert_eq!(Arc::as_ptr(&s.closer()).cast::<()>(), inner);
}

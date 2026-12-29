//! The files as a session, so that the explorer and whatever else reads a catalog work
//! on them as on a server. It reads them again when one of them changed; it runs nothing.

use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, ColumnInfo, DriverError, ErrorKind, ExecOutcome, IndexDefinition, IndexInfo,
    Param, RowStream, SchemaObjects, SequenceDefinition, ServerInfo, Session, TableDefinition,
    TableDetails, TableEntry,
};

use super::{DEFAULT_SCHEMA, DdlCatalog, DdlSource, DdlTable};
use crate::CoreError;

/// When each file was written and its size; `None` for one that is not there.
type Stamps = Vec<Option<(SystemTime, u64)>>;

#[derive(Debug)]
pub(crate) struct DdlSession {
    source: DdlSource,
    stamps: Stamps,
    catalog: DdlCatalog,
}

impl DdlSession {
    pub fn open(source: &DdlSource) -> Result<Self, CoreError> {
        Ok(Self {
            stamps: stamps(source),
            catalog: source.load(DEFAULT_SCHEMA)?,
            source: source.clone(),
        })
    }

    fn reload(&mut self) -> Result<(), DriverError> {
        let now = stamps(&self.source);
        if now != self.stamps {
            self.catalog = self
                .source
                .load(DEFAULT_SCHEMA)
                .map_err(|error| DriverError::new(ErrorKind::Connection, error.to_string()))?;
            self.stamps = now;
        }
        Ok(())
    }

    fn table(&self, schema: &str, table: &str) -> Option<&DdlTable> {
        self.catalog.schemas.get(schema)?.tables.get(table)
    }
}

fn stamps(source: &DdlSource) -> Stamps {
    source
        .files
        .iter()
        .map(|path| {
            let found = std::fs::metadata(path).ok()?;
            Some((found.modified().ok()?, found.len()))
        })
        .collect()
}

fn no_server() -> DriverError {
    DriverError::new(
        ErrorKind::Unsupported,
        "a DDL data source has no server to run statements on",
    )
}

/// There is never anything to cancel or to close.
#[derive(Debug)]
struct Offline;

#[async_trait]
impl Canceller for Offline {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait]
impl Closer for Offline {
    async fn close(&self) {}

    fn is_closed(&self) -> bool {
        false
    }
}

#[async_trait]
impl Session for DdlSession {
    async fn execute_with_params(
        &mut self,
        _sql: &str,
        _params: &[Option<Param>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        Err(no_server())
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(no_server())
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        self.reload()?;
        Ok(self.catalog.schemas.keys().cloned().collect())
    }

    async fn list_schema(&mut self, schema: &str) -> Result<SchemaObjects, DriverError> {
        self.reload()?;
        let tables = self.catalog.schemas.get(schema).into_iter();
        Ok(SchemaObjects {
            tables: tables
                .flat_map(|schema| schema.tables.keys())
                .map(|name| TableEntry {
                    name: name.clone(),
                    ..TableEntry::default()
                })
                .collect(),
            ..SchemaObjects::default()
        })
    }

    async fn describe_table(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<TableDetails, DriverError> {
        let Some(found) = self.table(schema, table) else {
            return Ok(TableDetails::default());
        };
        let columns = found.definition.columns.iter().map(|column| ColumnInfo {
            name: column.name.clone(),
            type_name: column.type_name.clone(),
            nullable: !column.not_null,
            enum_labels: Vec::new(),
        });
        // A key has an index of its own name.
        let keys = found.keys.iter().map(|key| (&key.name, true));
        let explicit = found.definition.indexes.iter();
        let mut indexes: Vec<IndexInfo> = keys
            .chain(explicit.map(|index| (&index.name, index.unique)))
            .map(|(name, unique)| IndexInfo {
                name: name.clone(),
                unique,
            })
            .collect();
        indexes.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(TableDetails {
            columns: columns.collect(),
            keys: found.keys.clone(),
            foreign_keys: found.foreign_keys.clone(),
            indexes,
            row_locator: None,
        })
    }

    async fn table_definition(
        &mut self,
        schema: &str,
        table: &str,
    ) -> Result<Option<TableDefinition>, DriverError> {
        Ok(self
            .table(schema, table)
            .map(|found| found.definition.clone()))
    }

    async fn sequence_definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<SequenceDefinition>, DriverError> {
        let sequences = self.catalog.schemas.get(schema).into_iter();
        Ok(sequences
            .flat_map(|schema| schema.sequences.values())
            .filter(|sequence| sequence.owned_by.is_none())
            .cloned()
            .collect())
    }

    async fn describe_index(
        &mut self,
        schema: &str,
        index: &str,
    ) -> Result<Option<IndexDefinition>, DriverError> {
        let tables = self.catalog.schemas.get(schema).into_iter();
        Ok(tables
            .flat_map(|schema| schema.tables.values())
            .flat_map(|table| &table.definition.indexes)
            .find(|found| found.name == index)
            .cloned())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(Offline)
    }

    fn closer(&self) -> Arc<dyn Closer> {
        Arc::new(Offline)
    }

    fn take_sent(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Ok(ServerInfo {
            product: "DDL files".to_owned(),
            version: String::new(),
        })
    }
}

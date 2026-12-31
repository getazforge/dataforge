//! What the explorer reads from the catalog: DDL scripts and table definitions.

use df_core::{CoreError, schema_ddl, table_ddl, view_ddl};
use df_driver_api::{Engine, TableDefinition};

use super::{Core, Opener, get_or_open};

/// The object to script, one variant for each of the core's generators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DdlRequest {
    Table {
        schema: String,
        table: String,
        /// The schema the script creates the table in.
        target_schema: String,
    },
    /// A view or a materialized view.
    View {
        schema: String,
        name: String,
    },
    Schema {
        schema: String,
    },
}

impl Core {
    pub(super) async fn generate_ddl(
        &self,
        engine: Engine,
        request: DdlRequest,
    ) -> Result<String, CoreError> {
        let mut slot = self.ddl_session.lock().await;
        let session = get_or_open(&mut slot, self.session(Opener::Definitions))
            .await?
            .as_mut();
        let script = match &request {
            DdlRequest::Table {
                schema,
                table,
                target_schema,
            } => table_ddl(engine, session, schema, table, target_schema).await,
            DdlRequest::View { schema, name } => view_ddl(engine, session, schema, name).await,
            DdlRequest::Schema { schema } => schema_ddl(engine, session, schema).await,
        };
        // A lost connection would otherwise fail every later script.
        if script.is_err() {
            *slot = None;
        }
        script
    }

    pub(super) async fn table_definition(
        &self,
        schema: &str,
        table: &str,
    ) -> Result<TableDefinition, CoreError> {
        let mut slot = self.ddl_session.lock().await;
        let session = get_or_open(&mut slot, self.session(Opener::Definitions)).await?;
        let definition = session.table_definition(schema, table).await;
        if definition.is_err() {
            *slot = None;
        }
        definition?.ok_or_else(|| CoreError::TableNotFound(format!("{schema}.{table}")))
    }
}

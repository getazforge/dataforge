//! What the server's `information_schema` says it holds.

use df_driver_api::{DriverError, ExecOutcome, Session};

use crate::MySqlSession;

/// The databases, MySQL's schemas, without the server's own.
const SCHEMAS: &str = "select schema_name from information_schema.schemata \
     where schema_name not in ('information_schema', 'mysql', 'performance_schema', 'sys') \
     order by schema_name";

pub(crate) async fn list_schemas(session: &mut MySqlSession) -> Result<Vec<String>, DriverError> {
    match session.execute(SCHEMAS, usize::MAX).await? {
        ExecOutcome::Rows(set) => Ok(set.rows.into_iter().flatten().flatten().collect()),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}

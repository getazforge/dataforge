//! What it takes to create a table again, read from `information_schema`. Names are
//! unquoted; types, expressions and definitions are SQL that can be written back.

mod column;
mod constraint;
mod expression;

use df_driver_api::{DriverError, TableDefinition};

use crate::MySqlSession;
use crate::catalog::{flag, query, text};
use crate::describe;

const TABLE: &str = "select table_type = 'BASE TABLE', create_options like '%partitioned%', \
       table_comment, table_collation, \
       table_collation = (select default_collation_name from information_schema.schemata s \
         where s.schema_name = t.table_schema) \
     from information_schema.tables t \
     where table_schema = ? and table_name = ?";

/// `None` when there is no such table. The partitions of a partitioned table are not
/// read: it is only marked as not ordinary.
pub(crate) async fn table(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
) -> Result<Option<TableDefinition>, DriverError> {
    let params = describe::params(schema, table);
    let Some(row) = query(session, TABLE, &params).await?.pop() else {
        return Ok(None);
    };
    let base = flag(&row, 0);
    let comment = text(&row, 2);
    // What a column may leave unsaid. A table's own collation has no field, so under
    // one that is not the database's every column says its own.
    let inherited = flag(&row, 4).then(|| text(&row, 3));
    let mut definition = TableDefinition {
        ordinary: base && !flag(&row, 1),
        // A view's "comment" is the word `VIEW`.
        comment: (base && !comment.is_empty()).then_some(comment),
        ..TableDefinition::default()
    };
    definition.columns = column::read(session, schema, table, inherited.as_deref()).await?;
    constraint::read(session, schema, table, &mut definition).await?;
    Ok(Some(definition))
}

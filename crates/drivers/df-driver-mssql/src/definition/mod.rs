//! What it takes to create a table or a view again, read from the `sys.*` catalog views.
//! Names are unquoted; types, expressions and definitions are SQL that can be written back.
//!
//! A table's and a column's comment is the extended property `MS_Description`; the comments of
//! indexes and views are not read. Neither is whether a constraint or an index is disabled.

mod column;
mod constraint;
mod details;
mod index;
mod view;

use df_driver_api::{DriverError, Param, TableDefinition};

use crate::MssqlSession;
use crate::catalog::{cell, flag, query, text};

pub use column::system_type;
pub(crate) use details::{describe, referencing_keys};
pub(crate) use view::view;

/// The object's id, whether it is an ordinary table (not a view, and not partitioned,
/// temporal, memory-optimized or external) and its comment.
const TABLE: &str = "select o.object_id, \
       case when t.temporal_type = 0 and t.is_memory_optimized = 0 and t.is_external = 0 \
         and not exists (select 1 from sys.indexes i \
           join sys.partition_schemes p on p.data_space_id = i.data_space_id \
           where i.object_id = o.object_id and i.index_id in (0, 1)) then 1 else 0 end, \
       nullif(cast(e.value as nvarchar(max)), '') \
     from sys.objects o \
     join sys.schemas s on s.schema_id = o.schema_id \
     left join sys.tables t on t.object_id = o.object_id \
     left join sys.extended_properties e on e.class = 1 and e.major_id = o.object_id \
       and e.minor_id = 0 and e.name = N'MS_Description' \
     where s.name = ? and o.name = ? and o.type in ('U', 'V')";

/// `None` when there is no such table. Names match as the database's collation has it.
pub(crate) async fn table(
    session: &mut MssqlSession,
    schema: &str,
    table: &str,
) -> Result<Option<TableDefinition>, DriverError> {
    let Some((object, ordinary, comment)) = find(session, schema, table).await? else {
        return Ok(None);
    };
    let mut definition = TableDefinition {
        ordinary,
        comment,
        columns: column::read(session, &object).await?,
        ..TableDefinition::default()
    };
    definition.constraints = constraint::read(session, &object).await?;
    definition.indexes = index::read(session, &object, schema, table).await?;
    Ok(Some(definition))
}

/// The parameter the catalog queries take for the table or view, whether it is an ordinary
/// table, and its comment.
async fn find(
    session: &mut MssqlSession,
    schema: &str,
    table: &str,
) -> Result<Option<([Option<Param>; 1], bool, Option<String>)>, DriverError> {
    let params = [schema, table].map(|name| Some(Param::Text(name.to_owned())));
    let found = query(session, TABLE, &params).await?.pop();
    Ok(found.map(|row| {
        let object = [Some(Param::Text(text(&row, 0)))];
        (object, flag(&row, 1), cell(&row, 2))
    }))
}

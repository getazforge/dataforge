//! The keys, checks and foreign keys of a definition, in that order.

use df_driver_api::{ConstraintDefinition, DriverError, Param, Row};
use df_sql::quote::mssql_ident;

use crate::MssqlSession;
use crate::catalog::{flag, query, text};

/// One row per column of each primary and unique key, the primary key first.
pub(super) const KEYS: &str = "select k.name, \
       case k.type when 'PK' then 'PRIMARY KEY' else 'UNIQUE' end, \
       i.type_desc, c.name, ic.is_descending_key \
     from sys.key_constraints k \
     join sys.indexes i on i.object_id = k.parent_object_id and i.index_id = k.unique_index_id \
     join sys.index_columns ic \
       on ic.object_id = i.object_id and ic.index_id = i.index_id and ic.key_ordinal > 0 \
     join sys.columns c on c.object_id = ic.object_id and c.column_id = ic.column_id \
     where k.parent_object_id = ? \
     order by k.type, k.name, ic.key_ordinal";

const CHECKS: &str = "select name, definition, is_not_for_replication \
     from sys.check_constraints where parent_object_id = ? order by name";

/// One row per column of each foreign key. A `where` on the table at one end follows, and
/// [`FOREIGN_KEYS_ORDER`].
const FOREIGN_KEYS: &str = "select f.name, c.name, schema_name(r.schema_id), r.name, rc.name, \
       f.delete_referential_action_desc, f.update_referential_action_desc, \
       f.is_not_for_replication, schema_name(f.schema_id), object_name(f.parent_object_id) \
     from sys.foreign_keys f \
     join sys.foreign_key_columns fc on fc.constraint_object_id = f.object_id \
     join sys.columns c \
       on c.object_id = fc.parent_object_id and c.column_id = fc.parent_column_id \
     join sys.objects r on r.object_id = fc.referenced_object_id \
     join sys.columns rc \
       on rc.object_id = fc.referenced_object_id and rc.column_id = fc.referenced_column_id";

/// A name is given once in a schema.
const FOREIGN_KEYS_ORDER: &str = "order by schema_name(f.schema_id), object_name(f.parent_object_id), f.name, \
     fc.constraint_column_id";

const NOT_FOR_REPLICATION: &str = " NOT FOR REPLICATION";

pub(super) async fn read(
    session: &mut MssqlSession,
    object: &[Option<Param>],
) -> Result<Vec<ConstraintDefinition>, DriverError> {
    let mut constraints: Vec<ConstraintDefinition> = by_name(&query(session, KEYS, object).await?)
        .map(key)
        .collect();
    for row in query(session, CHECKS, object).await? {
        let replication = if flag(&row, 2) {
            NOT_FOR_REPLICATION
        } else {
            ""
        };
        constraints.push(ConstraintDefinition {
            name: text(&row, 0),
            definition: format!("CHECK{replication} {}", text(&row, 1)),
            references: None,
        });
    }
    let foreign_keys = foreign_keys(session, object).await?;
    constraints.extend(by_name(&foreign_keys).map(foreign_key));
    Ok(constraints)
}

/// The rows of the table's foreign keys.
pub(super) async fn foreign_keys(
    session: &mut MssqlSession,
    object: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    let sql = format!("{FOREIGN_KEYS} where f.parent_object_id = ? {FOREIGN_KEYS_ORDER}");
    query(session, &sql, object).await
}

/// The rows of the foreign keys that point to the table, with the schema and the name of
/// their own last.
pub(super) async fn referencing_keys(
    session: &mut MssqlSession,
    object: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    let sql = format!("{FOREIGN_KEYS} where f.referenced_object_id = ? {FOREIGN_KEYS_ORDER}");
    query(session, &sql, object).await
}

/// The rows of each constraint, which is named in the first cell.
pub(super) fn by_name(rows: &[Row]) -> impl Iterator<Item = &[Row]> {
    rows.chunk_by(|a, b| text(a, 0) == text(b, 0))
}

fn key(rows: &[Row]) -> ConstraintDefinition {
    let columns: Vec<String> = rows
        .iter()
        .map(|row| {
            let descending = if flag(row, 4) { " DESC" } else { "" };
            format!("{}{descending}", mssql_ident(&text(row, 3)))
        })
        .collect();
    ConstraintDefinition {
        name: text(&rows[0], 0),
        definition: format!(
            "{} {} ({})",
            text(&rows[0], 1),
            text(&rows[0], 2),
            columns.join(", ")
        ),
        references: None,
    }
}

fn foreign_key(rows: &[Row]) -> ConstraintDefinition {
    let columns = |index: usize| {
        let names: Vec<String> = rows
            .iter()
            .map(|row| mssql_ident(&text(row, index)))
            .collect();
        names.join(", ")
    };
    let first = &rows[0];
    let (schema, table) = (text(first, 2), text(first, 3));
    let mut definition = format!(
        "FOREIGN KEY ({}) REFERENCES {}.{} ({})",
        columns(1),
        mssql_ident(&schema),
        mssql_ident(&table),
        columns(4)
    );
    for (event, action) in [("DELETE", text(first, 5)), ("UPDATE", text(first, 6))] {
        if action != "NO_ACTION" {
            definition += &format!(" ON {event} {}", action.replace('_', " "));
        }
    }
    if flag(first, 7) {
        definition += NOT_FOR_REPLICATION;
    }
    ConstraintDefinition {
        name: text(first, 0),
        definition,
        references: Some((schema, table)),
    }
}

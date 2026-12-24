//! The indexes that no constraint creates by itself.

use df_driver_api::{DriverError, IndexDefinition, Param, Row};
use df_sql::quote::mssql_ident;

use crate::MssqlSession;
use crate::catalog::{cell, flag, query, text};

/// One row per column of each index, keys in key order. A column that is only there to
/// partition the index is left out.
const INDEXES: &str = "select i.name, i.is_unique, lower(i.type_desc), c.name, \
       ic.is_descending_key, ic.is_included_column, i.filter_definition \
     from sys.indexes i \
     join sys.index_columns ic on ic.object_id = i.object_id and ic.index_id = i.index_id \
     join sys.columns c on c.object_id = ic.object_id and c.column_id = ic.column_id \
     where i.object_id = ? and i.type > 0 and i.is_hypothetical = 0 \
       and i.is_primary_key = 0 and i.is_unique_constraint = 0 \
       and (ic.key_ordinal > 0 or ic.is_included_column = 1 or ic.partition_ordinal = 0) \
     order by i.name, ic.key_ordinal, ic.index_column_id";

pub(super) async fn read(
    session: &mut MssqlSession,
    object: &[Option<Param>],
    schema: &str,
    table: &str,
) -> Result<Vec<IndexDefinition>, DriverError> {
    let rows = query(session, INDEXES, object).await?;
    Ok(rows
        .chunk_by(|a, b| text(a, 0) == text(b, 0))
        .map(|index| {
            let method = text(&index[0], 2);
            IndexDefinition {
                schema: schema.to_owned(),
                name: text(&index[0], 0),
                table: table.to_owned(),
                unique: flag(&index[0], 1),
                elements: elements(&method, index),
                method,
                comment: None,
                tablespace: None,
                clustered: false,
                replica_identity: false,
            }
        })
        .collect())
}

/// What follows the table in `create index`: the key columns, then `include` and `where`.
fn elements(method: &str, rows: &[Row]) -> String {
    let columns = |included: bool| {
        let names: Vec<String> = rows
            .iter()
            .filter(|row| flag(row, 5) == included)
            .map(|row| {
                let descending = if flag(row, 4) { " DESC" } else { "" };
                format!("{}{descending}", mssql_ident(&text(row, 3)))
            })
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let mut elements = match method {
        // It holds every column, and names none.
        "clustered columnstore" => String::new(),
        // Its columns are catalogued as included ones.
        "nonclustered columnstore" => format!("({})", columns(true).unwrap_or_default()),
        _ => {
            let mut elements = format!("({})", columns(false).unwrap_or_default());
            if let Some(included) = columns(true) {
                elements += &format!(" INCLUDE ({included})");
            }
            elements
        }
    };
    if let Some(filter) = cell(&rows[0], 6) {
        elements += &format!(" WHERE {filter}");
    }
    elements
}

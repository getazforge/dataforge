//! A table as the explorer and a table tab use it, read by the queries of its definition.

use df_driver_api::{
    DriverError, ForeignKey, IndexInfo, KeyInfo, ReferencingKey, Row, TableDetails,
};

use super::{column, constraint, find, index};
use crate::MssqlSession;
use crate::catalog::{query, text};

/// The address of a row's slot. Undocumented, and another value once the row moves.
const ROW_LOCATOR: &str = "%%physloc%%";

/// Empty when there is no such table.
pub(crate) async fn describe(
    session: &mut MssqlSession,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DriverError> {
    let Some((object, ordinary, _)) = find(session, schema, table).await? else {
        return Ok(TableDetails::default());
    };
    let columns = column::details(session, &object).await?;

    let key_rows = query(session, constraint::KEYS, &object).await?;
    let mut keys: Vec<KeyInfo> = constraint::by_name(&key_rows).map(key).collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name));

    let foreign_key_rows = constraint::foreign_keys(session, &object).await?;
    let foreign_keys = constraint::by_name(&foreign_key_rows)
        .map(foreign_key)
        .collect();

    // A key's index is named as the key, and is not among the definition's indexes.
    let mut indexes: Vec<IndexInfo> = index::read(session, &object, schema, table)
        .await?
        .into_iter()
        .map(|index| IndexInfo {
            name: index.name,
            unique: index.unique,
        })
        .chain(keys.iter().map(|key| IndexInfo {
            name: key.name.clone(),
            unique: true,
        }))
        .collect();
    indexes.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(TableDetails {
        columns,
        keys,
        foreign_keys,
        indexes,
        row_locator: ordinary.then(|| ROW_LOCATOR.to_owned()),
    })
}

pub(crate) async fn referencing_keys(
    session: &mut MssqlSession,
    schema: &str,
    table: &str,
) -> Result<Vec<ReferencingKey>, DriverError> {
    let Some((object, ..)) = find(session, schema, table).await? else {
        return Ok(Vec::new());
    };
    let rows = constraint::referencing_keys(session, &object).await?;
    // Two schemas may have a key of one name.
    let by_key = rows.chunk_by(|a, b| [8, 9, 0].iter().all(|&at| text(a, at) == text(b, at)));
    let keys = by_key.map(|rows| ReferencingKey {
        schema: text(&rows[0], 8),
        table: text(&rows[0], 9),
        key: foreign_key(rows),
    });
    Ok(keys.collect())
}

/// The values of one column of a constraint's rows.
fn cells(rows: &[Row], index: usize) -> Vec<String> {
    rows.iter().map(|row| text(row, index)).collect()
}

fn key(rows: &[Row]) -> KeyInfo {
    KeyInfo {
        name: text(&rows[0], 0),
        columns: cells(rows, 3),
        primary: text(&rows[0], 1) == "PRIMARY KEY",
    }
}

fn foreign_key(rows: &[Row]) -> ForeignKey {
    ForeignKey {
        name: text(&rows[0], 0),
        columns: cells(rows, 1),
        referenced_schema: text(&rows[0], 2),
        referenced_table: text(&rows[0], 3),
        referenced_columns: cells(rows, 4),
    }
}

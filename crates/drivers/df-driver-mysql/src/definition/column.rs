//! The columns of a definition.

use df_driver_api::{ColumnDefault, ColumnDefinition, DriverError, ErrorKind, Row};
use df_sql::ddl::mysql::literal;
use df_sql::quote::mysql_ident;

use super::expression::as_written;
use crate::MySqlSession;
use crate::catalog::{flag, query, text};
use crate::describe;

pub(super) async fn read(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
    inherited_collation: Option<&str>,
) -> Result<Vec<ColumnDefinition>, DriverError> {
    let mut columns = Vec::new();
    for row in describe::columns(session, &describe::params(schema, table)).await? {
        let name = text(&row, 0);
        let extra = text(&row, 6);
        let mut type_name = text(&row, 1);
        if let Some(reference_system) = cell(&row, 9) {
            type_name = format!("{type_name} srid {reference_system}");
        }
        let mut literal_default = cell(&row, 5);
        let binary = matches!(text(&row, 3).as_str(), "binary" | "varbinary");
        if binary && literal_default.is_some() && !extra.contains("DEFAULT_GENERATED") {
            literal_default = Some(binary_default(session, schema, table, &name).await?);
        }
        let not_null = !flag(&row, 2);
        let collation =
            cell(&row, 4).filter(|collation| inherited_collation != Some(collation.as_str()));
        let comment = Some(text(&row, 8)).filter(|comment| !comment.is_empty());
        let default = default(&row, &extra, literal_default, not_null)
            .map_err(|attribute| unsupported(&name, attribute))?;
        columns.push(ColumnDefinition {
            name,
            type_name,
            collation,
            not_null,
            default,
            comment,
        });
    }
    Ok(columns)
}

fn cell(row: &Row, index: usize) -> Option<String> {
    row.get(index).cloned().flatten()
}

/// `information_schema` cuts a binary default at its first zero byte, so the server is
/// asked for the value itself. The join gives one row whatever the table holds.
async fn binary_default(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
    column: &str,
) -> Result<String, DriverError> {
    let sql = format!(
        "select hex(default(t.{})) from (select 1) one left join {}.{} t on false",
        mysql_ident(column),
        mysql_ident(schema),
        mysql_ident(table)
    );
    let rows = query(session, &sql, &[]).await?;
    Ok(rows.first().map(|row| text(row, 0)).unwrap_or_default())
}

/// The column's default, generation or numbering. The error names what the definition
/// has no room for, so that it is not silently left out.
fn default(
    row: &Row,
    extra: &str,
    literal_default: Option<String>,
    not_null: bool,
) -> Result<ColumnDefault, &'static str> {
    if extra.contains("INVISIBLE") {
        return Err("is invisible");
    }
    if extra.contains("auto_increment") {
        return Ok(ColumnDefault::Identity { always: false });
    }
    if extra.contains("VIRTUAL GENERATED") || extra.contains("STORED GENERATED") {
        return Ok(ColumnDefault::Generated {
            expression: as_written(&text(row, 7)),
            stored: extra.contains("STORED GENERATED"),
        });
    }
    let value = literal_default.map(|value| match text(row, 3).as_str() {
        _ if extra.contains("DEFAULT_GENERATED") => expression_default(&value),
        "bit" => value,
        "binary" | "varbinary" if !value.is_empty() => format!("0x{value}"),
        _ => literal(&value),
    });
    // `on update` has no field of its own: it follows the default it is written after.
    let value = match (value, extra.split_once("on update ")) {
        (value, None) => value,
        (Some(value), Some((_, on_update))) => Some(format!("{value} on update {on_update}")),
        (None, Some((_, on_update))) if !not_null => Some(format!("null on update {on_update}")),
        (None, Some(_)) => return Err("has `on update` and no default"),
    };
    Ok(value.map_or(ColumnDefault::None, ColumnDefault::Expression))
}

/// Only the current time is written bare; any other expression goes in parentheses.
fn expression_default(value: &str) -> String {
    if value.starts_with("CURRENT_TIMESTAMP") {
        value.to_owned()
    } else {
        format!("({})", as_written(value))
    }
}

fn unsupported(column: &str, attribute: &str) -> DriverError {
    DriverError::new(
        ErrorKind::Unsupported,
        format!("column {column} {attribute}, which DataForge cannot keep yet"),
    )
}

//! MariaDB's sequences. The server lists them among its tables, and each one is a table
//! of one row that says how it counts.

use df_driver_api::{DriverError, ErrorKind, Row, SequenceDefinition};
use df_sql::quote::mysql_ident;

use crate::MySqlSession;
use crate::catalog::{query, text};
use crate::describe;

/// The type of a sequence is that of its columns; before MariaDB 11.5 it is `bigint`.
const SEQUENCES: &str = "select t.table_name, t.table_comment, c.column_type \
     from information_schema.tables t join information_schema.columns c \
       on c.table_schema = t.table_schema and c.table_name = t.table_name \
       and c.ordinal_position = 1 \
     where t.table_schema = ? and t.table_type = 'SEQUENCE' \
     order by t.table_name";

/// The sequences of `schema`, by name. MySQL has none and is not asked.
pub(crate) async fn definitions(
    session: &mut MySqlSession,
    schema: &str,
) -> Result<Vec<SequenceDefinition>, DriverError> {
    if !session.flavor.has_sequences() {
        return Ok(Vec::new());
    }
    let [schema_param, _] = describe::params(schema, "");
    let mut sequences = Vec::new();
    for listed in query(session, SEQUENCES, &[schema_param]).await? {
        let name = text(&listed, 0);
        let column_type = text(&listed, 2);
        if !column_type.starts_with("bigint") || column_type.contains("unsigned") {
            return Err(unreadable(&name, &format!("counts in {column_type}")));
        }
        let sql = format!(
            "select start_value, increment, minimum_value, maximum_value, cache_size, \
               cycle_option from {}.{}",
            mysql_ident(schema),
            mysql_ident(&name)
        );
        let row = query(session, &sql, &[]).await?.pop();
        let row = row.ok_or_else(|| unreadable(&name, "has no row"))?;
        let number = |index| number(&row, index).ok_or_else(|| unreadable(&name, "is too large"));
        sequences.push(SequenceDefinition {
            schema: schema.to_owned(),
            data_type: "bigint".to_owned(),
            start: number(0)?,
            increment: number(1)?,
            min_value: number(2)?,
            max_value: number(3)?,
            cache: number(4)?,
            cycle: number(5)? != 0,
            comment: Some(text(&listed, 1)).filter(|comment| !comment.is_empty()),
            owned_by: None,
            name,
        });
    }
    Ok(sequences)
}

fn number(row: &Row, index: usize) -> Option<i64> {
    text(row, index).parse().ok()
}

fn unreadable(name: &str, why: &str) -> DriverError {
    DriverError::new(
        ErrorKind::Unsupported,
        format!("sequence {name} {why}, which DataForge cannot keep yet"),
    )
}

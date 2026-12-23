//! What `information_schema` says one table is made of, one query per piece.

use df_driver_api::{
    ColumnInfo, DriverError, ExecOutcome, ForeignKey, IndexInfo, KeyInfo, Row, Session,
    TableDetails,
};

use crate::MySqlSession;

/// `column_type` is the type as declared, such as `varchar(20)` or `enum('a','b')`.
const COLUMNS: &str = "select column_name, column_type, is_nullable = 'YES' \
     from information_schema.columns \
     where table_schema = ? and table_name = ? \
     order by ordinal_position";

/// A foreign key may carry the name of a unique key, so its columns are left out.
const KEYS: &str = "select c.constraint_name, c.constraint_type = 'PRIMARY KEY', k.column_name \
     from information_schema.table_constraints c \
     join information_schema.key_column_usage k \
       on k.constraint_schema = c.constraint_schema and k.table_name = c.table_name \
       and k.constraint_name = c.constraint_name and k.referenced_table_name is null \
     where c.table_schema = ? and c.table_name = ? \
       and c.constraint_type in ('PRIMARY KEY', 'UNIQUE') \
     order by c.constraint_name, k.ordinal_position";

const FOREIGN_KEYS: &str = "select constraint_name, column_name, referenced_table_schema, \
       referenced_table_name, referenced_column_name \
     from information_schema.key_column_usage \
     where table_schema = ? and table_name = ? and referenced_table_name is not null \
     order by constraint_name, ordinal_position";

const INDEXES: &str = "select distinct index_name, non_unique = 0 \
     from information_schema.statistics \
     where table_schema = ? and table_name = ? \
     order by index_name";

/// A table that does not exist has no columns. MySQL has no row address, so there is no
/// row locator: the rows of a table without a primary key cannot be told apart.
pub(crate) async fn describe_table(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DriverError> {
    let params = [Some(schema.to_owned()), Some(table.to_owned())];
    let mut details = TableDetails::default();
    for row in query(session, COLUMNS, &params).await? {
        let type_name = text(&row, 1);
        details.columns.push(ColumnInfo {
            name: text(&row, 0),
            enum_labels: enum_labels(&type_name),
            type_name,
            nullable: flag(&row, 2),
        });
    }
    for row in query(session, KEYS, &params).await? {
        add_key_column(&mut details.keys, &row);
    }
    for row in query(session, FOREIGN_KEYS, &params).await? {
        add_foreign_key_column(&mut details.foreign_keys, &row);
    }
    for row in query(session, INDEXES, &params).await? {
        details.indexes.push(IndexInfo {
            name: text(&row, 0),
            unique: flag(&row, 1),
        });
    }
    Ok(details)
}

async fn query(
    session: &mut MySqlSession,
    sql: &str,
    params: &[Option<String>],
) -> Result<Vec<Row>, DriverError> {
    match session.execute_with_params(sql, params, usize::MAX).await? {
        ExecOutcome::Rows(set) => Ok(set.rows),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}

/// Appends one column of a key; the rows of a key come together, in key order.
fn add_key_column(keys: &mut Vec<KeyInfo>, row: &Row) {
    let (name, column) = (text(row, 0), text(row, 2));
    match keys.last_mut() {
        Some(key) if key.name == name => key.columns.push(column),
        _ => keys.push(KeyInfo {
            name,
            primary: flag(row, 1),
            columns: vec![column],
        }),
    }
}

fn add_foreign_key_column(keys: &mut Vec<ForeignKey>, row: &Row) {
    let (name, column, referenced) = (text(row, 0), text(row, 1), text(row, 4));
    match keys.last_mut() {
        Some(key) if key.name == name => {
            key.columns.push(column);
            key.referenced_columns.push(referenced);
        }
        _ => keys.push(ForeignKey {
            name,
            columns: vec![column],
            referenced_schema: text(row, 2),
            referenced_table: text(row, 3),
            referenced_columns: vec![referenced],
        }),
    }
}

/// The cell at `index`; none of the columns read here is nullable.
fn text(row: &Row, index: usize) -> String {
    row.get(index).cloned().flatten().unwrap_or_default()
}

/// A comparison, which MySQL answers with 1 or 0.
fn flag(row: &Row, index: usize) -> bool {
    text(row, index) == "1"
}

/// The labels in a column type such as `enum('a','it''s')`; empty for other types.
fn enum_labels(column_type: &str) -> Vec<String> {
    let Some(list) = column_type
        .strip_prefix("enum(")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return Vec::new();
    };
    let mut labels = Vec::new();
    let mut label = String::new();
    let mut quoted = false;
    let mut chars = list.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // A quote or a backslash inside a label comes doubled.
            '\'' | '\\' if quoted && chars.next_if_eq(&c).is_some() => label.push(c),
            '\'' => {
                if quoted {
                    labels.push(std::mem::take(&mut label));
                }
                quoted = !quoted;
            }
            _ if quoted => label.push(c),
            _ => {}
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::enum_labels;

    #[test]
    fn reads_the_labels_of_an_enum_type() {
        for (column_type, labels) in [
            ("enum('new','paid')", &["new", "paid"][..]),
            ("enum('it''s','a,b','(c)','')", &["it's", "a,b", "(c)", ""]),
            (r"enum('a\\b')", &[r"a\b"]),
            ("set('a','b')", &[]),
            ("varchar(20)", &[]),
        ] {
            assert_eq!(enum_labels(column_type), labels, "{column_type}");
        }
    }
}

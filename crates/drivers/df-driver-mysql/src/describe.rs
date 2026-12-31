//! What `information_schema` says one table is made of, one query per piece.

use df_driver_api::{
    ColumnInfo, DriverError, ForeignKey, IndexInfo, KeyInfo, Param, ReferencingKey, Row,
    TableDetails,
};

use crate::MySqlSession;
use crate::catalog::{flag, query, text};
use crate::flavor::Flavor;

/// `column_type` is the type as declared, such as `varchar(20)` or `enum('a','b')`.
/// What follows the third column is read only for a table's definition.
fn columns_query(flavor: Flavor) -> String {
    format!(
        "select column_name, column_type, is_nullable = 'YES', data_type, collation_name, \
           column_default, extra, generation_expression, column_comment, {} \
         from information_schema.columns \
         where table_schema = ? and table_name = ? \
         order by ordinal_position",
        flavor.reference_system()
    )
}

/// A foreign key may carry the name of a unique key, so its columns are left out.
const KEYS: &str = "select c.constraint_name, c.constraint_type = 'PRIMARY KEY', k.column_name \
     from information_schema.table_constraints c \
     join information_schema.key_column_usage k \
       on k.constraint_schema = c.constraint_schema and k.table_name = c.table_name \
       and k.constraint_name = c.constraint_name and k.referenced_table_name is null \
     where c.table_schema = ? and c.table_name = ? \
       and c.constraint_type in ('PRIMARY KEY', 'UNIQUE') \
     order by c.constraint_name, k.ordinal_position";

/// The rules are read only for a table's definition. A `where` on the table at one end
/// follows, and [`FOREIGN_KEYS_ORDER`].
const FOREIGN_KEYS: &str = "select k.constraint_name, k.column_name, \
       k.referenced_table_schema, k.referenced_table_name, k.referenced_column_name, \
       r.delete_rule, r.update_rule, k.table_schema, k.table_name \
     from information_schema.key_column_usage k \
     join information_schema.referential_constraints r \
       on r.constraint_schema = k.constraint_schema and r.table_name = k.table_name \
       and r.constraint_name = k.constraint_name";

const FOREIGN_KEYS_ORDER: &str =
    "order by k.table_schema, k.table_name, k.constraint_name, k.ordinal_position";

/// One row per part of each index. What follows the second column is read only for a
/// table's definition.
fn indexes_query(flavor: Flavor) -> String {
    format!(
        "select index_name, non_unique = 0, column_name, sub_part, collation = 'D', {} \
         from information_schema.statistics \
         where table_schema = ? and table_name = ? \
         order by index_name, seq_in_index",
        flavor.index_columns()
    )
}

/// A table that does not exist has no columns. MySQL has no row address, so there is no
/// row locator: the rows of a table without a primary key cannot be told apart.
pub(crate) async fn describe_table(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DriverError> {
    let params = params(schema, table);
    let mut details = TableDetails::default();
    for row in columns(session, &params).await? {
        let type_name = text(&row, 1);
        details.columns.push(ColumnInfo {
            name: text(&row, 0),
            enum_labels: enum_labels(&type_name),
            type_name,
            nullable: flag(&row, 2),
        });
    }
    details.keys = keys(session, &params).await?;
    for row in foreign_keys(session, &params).await? {
        add_foreign_key_column(&mut details.foreign_keys, &row);
    }
    for row in index_parts(session, &params).await? {
        let name = text(&row, 0);
        if details
            .indexes
            .last()
            .is_none_or(|index| index.name != name)
        {
            details.indexes.push(IndexInfo {
                name,
                unique: flag(&row, 1),
            });
        }
    }
    Ok(details)
}

/// The parameters of the queries about one table.
pub(crate) fn params(schema: &str, table: &str) -> [Option<Param>; 2] {
    [schema, table].map(|name| Some(Param::Text(name.to_owned())))
}

/// The rows of [`columns_query`], in the table's order.
pub(crate) async fn columns(
    session: &mut MySqlSession,
    params: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    query(session, &columns_query(session.flavor), params).await
}

/// The primary key and the unique constraints.
pub(crate) async fn keys(
    session: &mut MySqlSession,
    params: &[Option<Param>],
) -> Result<Vec<KeyInfo>, DriverError> {
    let mut keys = Vec::new();
    for row in query(session, KEYS, params).await? {
        add_key_column(&mut keys, &row);
    }
    Ok(keys)
}

/// The rows of [`FOREIGN_KEYS`], those of one key together.
pub(crate) async fn foreign_keys(
    session: &mut MySqlSession,
    params: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    let sql = format!(
        "{FOREIGN_KEYS} where k.table_schema = ? and k.table_name = ? \
           and k.referenced_table_name is not null {FOREIGN_KEYS_ORDER}"
    );
    query(session, &sql, params).await
}

pub(crate) async fn referencing_keys(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
) -> Result<Vec<ReferencingKey>, DriverError> {
    let sql = format!(
        "{FOREIGN_KEYS} where k.referenced_table_schema = ? and k.referenced_table_name = ? \
         {FOREIGN_KEYS_ORDER}"
    );
    let rows = query(session, &sql, &params(schema, table)).await?;
    let by_table = rows.chunk_by(|a, b| [7, 8].iter().all(|&at| text(a, at) == text(b, at)));
    let keys = by_table.flat_map(|rows| {
        let mut keys = Vec::new();
        for row in rows {
            add_foreign_key_column(&mut keys, row);
        }
        keys.into_iter().map(|key| ReferencingKey {
            schema: text(&rows[0], 7),
            table: text(&rows[0], 8),
            key,
        })
    });
    Ok(keys.collect())
}

/// The rows of [`indexes_query`], those of one index together and in its order.
pub(crate) async fn index_parts(
    session: &mut MySqlSession,
    params: &[Option<Param>],
) -> Result<Vec<Row>, DriverError> {
    query(session, &indexes_query(session.flavor), params).await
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

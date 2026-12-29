//! Following a foreign key: the row a cell points to, in its own table tab (GRD-018).

use df_driver_api::{Column, ColumnInfo, Engine, ForeignKey, Session};
use df_sql::quote;

use super::TableGrid;
use crate::CoreError;

impl TableGrid {
    /// Opens, on `session`, the table referenced by the foreign key that `column`
    /// belongs to, filtered to the row that window row `row` (0-based) points to.
    /// A column in several foreign keys follows the first one the catalog lists.
    pub async fn open_related(
        &self,
        session: Box<dyn Session>,
        row: usize,
        column: &str,
    ) -> Result<TableGrid, CoreError> {
        // The filter below is PostgreSQL's text: MySQL would misread it, and SQL Server
        // would lose the Unicode of a literal without `N`.
        if self.engine.speaks_mysql() || self.engine == Engine::SqlServer {
            return Err(CoreError::UnsupportedNavigation(self.engine));
        }
        let values = self
            .window
            .rows
            .get(row)
            .ok_or(CoreError::RowOutOfRange(row as u64 + 1))?;
        let (key, filter) = reference(
            &self.foreign_keys,
            &self.columns,
            &self.window.columns,
            values,
            column,
        )?;
        TableGrid::open_filtered(
            session,
            self.engine,
            &key.referenced_schema,
            &key.referenced_table,
            self.page_size,
            filter,
        )
        .await
    }
}

/// The foreign key `column` belongs to and the WHERE that selects the row referenced
/// by `row`, whose cells are in `shown` order.
fn reference<'a>(
    foreign_keys: &'a [ForeignKey],
    columns: &[ColumnInfo],
    shown: &[Column],
    row: &[Option<String>],
    column: &str,
) -> Result<(&'a ForeignKey, String), CoreError> {
    if !columns.iter().any(|c| c.name == column) {
        return Err(CoreError::UnknownColumn(column.to_owned()));
    }
    let key = foreign_keys
        .iter()
        .find(|key| key.columns.iter().any(|c| c == column))
        .ok_or_else(|| CoreError::NoForeignKey(column.to_owned()))?;
    let conditions = key
        .columns
        .iter()
        .zip(&key.referenced_columns)
        .map(|(from, to)| {
            let info = columns.iter().find(|c| c.name == *from);
            let index = shown.iter().position(|c| c.name == *from);
            let (Some(info), Some(index)) = (info, index) else {
                return Err(CoreError::UnknownColumn(from.clone()));
            };
            let value = row
                .get(index)
                .and_then(Option::as_deref)
                .ok_or_else(|| CoreError::NullReference(from.clone()))?;
            Ok(format!(
                "{} = {}",
                quote::ident(to),
                quote::typed_literal(value, &info.type_name)
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((key, conditions.join(" and ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Columns of the referencing table and their types.
    const COLUMNS: &[(&str, &str)] = &[
        ("id", "bigint"),
        ("customer_id", "bigint"),
        ("region", "text"),
        ("code", "integer"),
        ("Country Code", "character(2)"),
    ];

    fn foreign_key(table: &str, columns: &[&str], referenced: &[&str]) -> ForeignKey {
        let owned = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        ForeignKey {
            name: format!("{table}_fkey"),
            columns: owned(columns),
            referenced_schema: "sales".into(),
            referenced_table: table.into(),
            referenced_columns: owned(referenced),
        }
    }

    fn follow(row: &[Option<&str>], column: &str) -> Result<(String, String), CoreError> {
        let foreign_keys = [
            foreign_key("customers", &["customer_id"], &["id"]),
            foreign_key("stores", &["region", "code"], &["Region", "number"]),
            foreign_key("countries", &["Country Code"], &["code"]),
        ];
        let columns: Vec<ColumnInfo> = COLUMNS
            .iter()
            .map(|(name, type_name)| ColumnInfo {
                name: (*name).to_owned(),
                type_name: (*type_name).to_owned(),
                nullable: true,
                enum_labels: Vec::new(),
            })
            .collect();
        let shown: Vec<Column> = COLUMNS
            .iter()
            .map(|(name, type_name)| Column {
                name: (*name).to_owned(),
                type_name: (*type_name).to_owned(),
            })
            .collect();
        let row: Vec<Option<String>> = row.iter().map(|v| v.map(str::to_owned)).collect();
        reference(&foreign_keys, &columns, &shown, &row, column)
            .map(|(key, filter)| (key.referenced_table.clone(), filter))
    }

    const ROW: &[Option<&str>] = &[
        Some("1"),
        Some("7920"),
        Some("O'Brien"),
        Some("7"),
        Some("DO"),
    ];

    #[test]
    fn filters_the_referenced_table_on_the_values_of_the_row() {
        let composite = "\"Region\" = 'O''Brien' and number = 7";
        let cases = [
            ("customer_id", "customers", "id = 7920"),
            ("region", "stores", composite),
            ("code", "stores", composite),
            ("Country Code", "countries", "code = 'DO'"),
        ];
        for (column, table, filter) in cases {
            let followed = follow(ROW, column).unwrap();
            assert_eq!(followed, (table.to_owned(), filter.to_owned()), "{column}");
        }
    }

    #[test]
    fn refuses_what_points_to_no_row() {
        let nulls = &[Some("1"), None, Some("north"), None, Some("DO")];
        let cases = [
            ("id", "column id is not part of a foreign key"),
            ("nope", "column nope does not exist in this table"),
            (
                "customer_id",
                "column customer_id is NULL: the row references no other row",
            ),
            // One NULL column of a composite key is enough.
            (
                "region",
                "column code is NULL: the row references no other row",
            ),
        ];
        for (column, message) in cases {
            let refused = follow(nulls, column).unwrap_err();
            assert_eq!(refused.to_string(), message, "{column}");
        }
    }
}

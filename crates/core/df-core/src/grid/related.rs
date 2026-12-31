//! Following a foreign key, from either of its ends: the row a cell points to, and the
//! rows that point to it (GRD-018).

use df_driver_api::{Column, Engine, ForeignKey, ReferencingKey, Row, Session};

use super::TableGrid;
use super::clauses::reads_back;
use super::quoting::{quote_for, typed_literal};
use crate::CoreError;

/// The rows of a table that a foreign key ties to those of the table on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    pub schema: String,
    pub table: String,
    /// Each column on screen, and the one of `table` with the same value.
    columns: Vec<(String, String)>,
}

impl From<&ForeignKey> for Relation {
    fn from(key: &ForeignKey) -> Self {
        let from = key.columns.iter().cloned();
        Self {
            schema: key.referenced_schema.clone(),
            table: key.referenced_table.clone(),
            columns: from.zip(key.referenced_columns.iter().cloned()).collect(),
        }
    }
}

impl From<ReferencingKey> for Relation {
    fn from(ReferencingKey { schema, table, key }: ReferencingKey) -> Self {
        Self {
            schema,
            table,
            columns: key
                .referenced_columns
                .into_iter()
                .zip(key.columns)
                .collect(),
        }
    }
}

impl Relation {
    /// Whether the column on screen is part of the key.
    pub fn is_on(&self, column: &str) -> bool {
        self.columns.iter().any(|(from, _)| from == column)
    }

    /// The columns the rows are found by.
    pub fn found_by(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|(_, to)| to.as_str())
    }

    /// The WHERE that selects the rows tied to `row`, whose cells are in `shown` order.
    pub fn filter(
        &self,
        engine: Engine,
        shown: &[Column],
        row: &[Option<&str>],
    ) -> Result<String, CoreError> {
        let conditions = self
            .columns
            .iter()
            .map(|(from, to)| {
                let cell = shown
                    .iter()
                    .zip(row)
                    .find(|(column, _)| column.name == *from);
                let (column, value) = cell.ok_or_else(|| CoreError::UnknownColumn(from.clone()))?;
                let value = value.ok_or_else(|| CoreError::NullReference(from.clone()))?;
                if !reads_back(engine, &column.type_name, value) {
                    return Err(CoreError::UnreadableReference(from.clone()));
                }
                let value = typed_literal(engine, value, &column.type_name);
                Ok(format!("{} = {value}", quote_for(engine)(to)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(conditions.join(" and "))
    }
}

/// The relations of the table with those whose foreign keys point to it.
pub async fn referencing(
    session: &mut dyn Session,
    schema: &str,
    table: &str,
) -> Result<Vec<Relation>, CoreError> {
    let keys = session.referencing_keys(schema, table).await?;
    Ok(keys.into_iter().map(Relation::from).collect())
}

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
        let values = self
            .window
            .rows
            .get(row)
            .ok_or(CoreError::RowOutOfRange(row as u64 + 1))?;
        let shown = &self.window.columns;
        let (to, filter) = reference(self.engine, &self.foreign_keys, shown, values, column)?;
        TableGrid::open_filtered(
            session,
            self.engine,
            &to.schema,
            &to.table,
            self.page_size,
            filter,
        )
        .await
    }
}

/// The relation of the first foreign key `column` belongs to, and the WHERE that selects
/// the row referenced by `row`, whose cells are in `shown` order.
fn reference(
    engine: Engine,
    foreign_keys: &[ForeignKey],
    shown: &[Column],
    row: &Row,
    column: &str,
) -> Result<(Relation, String), CoreError> {
    if !shown.iter().any(|c| c.name == column) {
        return Err(CoreError::UnknownColumn(column.to_owned()));
    }
    let relation = foreign_keys
        .iter()
        .map(Relation::from)
        .find(|relation| relation.is_on(column))
        .ok_or_else(|| CoreError::NoForeignKey(column.to_owned()))?;
    let row: Vec<_> = row.iter().map(Option::as_deref).collect();
    let filter = relation.filter(engine, shown, &row)?;
    Ok((relation, filter))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Columns of the referencing table and their types.
    const COLUMNS: &[(&str, &str)] = &[
        ("id", "int8"),
        ("customer_id", "int8"),
        ("region", "text"),
        ("code", "int4"),
        ("Country Code", "bpchar"),
        ("on", "date"),
    ];

    fn shown(columns: &[(&str, &str)]) -> Vec<Column> {
        let column = |&(name, type_name): &(&str, &str)| Column {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
        };
        columns.iter().map(column).collect()
    }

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
            foreign_key("days", &["on"], &["day"]),
        ];
        let row: Vec<Option<String>> = row.iter().map(|v| v.map(str::to_owned)).collect();
        reference(
            Engine::Postgres,
            &foreign_keys,
            &shown(COLUMNS),
            &row,
            column,
        )
        .map(|(to, filter)| (to.table, filter))
    }

    const ROW: &[Option<&str>] = &[
        Some("1"),
        Some("7920"),
        Some("O'Brien"),
        Some("7"),
        Some("DO"),
        Some("2025-01-02"),
    ];

    #[test]
    fn filters_the_referenced_table_on_the_values_of_the_row() {
        let composite = "\"Region\" = 'O''Brien' and number = 7";
        let cases = [
            ("customer_id", "customers", "id = 7920"),
            ("region", "stores", composite),
            ("code", "stores", composite),
            ("Country Code", "countries", "code = 'DO'"),
            ("on", "days", "day = '2025-01-02'"),
        ];
        for (column, table, filter) in cases {
            let followed = follow(ROW, column).unwrap();
            assert_eq!(followed, (table.to_owned(), filter.to_owned()), "{column}");
        }
    }

    #[test]
    fn refuses_what_points_to_no_row() {
        let nulls = &[
            Some("1"),
            None,
            Some("north"),
            None,
            Some("DO"),
            Some("-000043-03-15"),
        ];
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
            ("on", "the value of column on cannot be looked up"),
        ];
        for (column, message) in cases {
            let refused = follow(nulls, column).unwrap_err();
            assert_eq!(refused.to_string(), message, "{column}");
        }
    }

    #[test]
    fn the_rows_that_point_to_a_row_are_found_by_their_own_columns() {
        let relation = Relation::from(ReferencingKey {
            schema: "hr".into(),
            table: "staff".into(),
            key: foreign_key("stores", &["Store Region", "store"], &["region", "code"]),
        });
        assert_eq!((&*relation.schema, &*relation.table), ("hr", "staff"));
        assert!(relation.is_on("code") && !relation.is_on("store"));
        assert_eq!(
            relation.found_by().collect::<Vec<_>>(),
            ["Store Region", "store"]
        );
        for (engine, expected) in [
            (Engine::MySql, "`Store Region` = 'O''Brien' and `store` = 7"),
            (
                Engine::SqlServer,
                "[Store Region] = N'O''Brien' and [store] = 7",
            ),
        ] {
            let filter = relation.filter(engine, &shown(COLUMNS), ROW).unwrap();
            assert_eq!(filter, expected);
        }
    }

    #[test]
    fn a_key_of_bytes_is_compared_as_bytes() {
        let relation = Relation::from(&foreign_key("files", &["file"], &["id"]));
        let row = [Some("0x00fF")];
        for (engine, type_name, expected) in [
            (Engine::MySql, "binary", "`id` = 0x00fF"),
            (Engine::SqlServer, "varbinary", "[id] = 0x00fF"),
            (Engine::MySql, "varchar", "`id` = '0x00fF'"),
        ] {
            let shown = shown(&[("file", type_name)]);
            assert_eq!(relation.filter(engine, &shown, &row).unwrap(), expected);
        }
    }
}

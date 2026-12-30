//! "Go to definition": the listed object that a name in a SQL text stands for. Nothing is
//! read from the server.

use df_sql::references::{TableReference, name_at, table_references_as};
use df_sql::{Dialect, statement_at_as};

use crate::completion::named;
use crate::{ObjectIndex, ObjectPath};

/// The object of `connection` named at `offset`, a byte offset of `sql`. An alias, or a
/// column behind one, gives its table. `None` for a name that no listed schema has, and for
/// one of three parts or more: it can name another database, which the index does not hold.
pub fn definition_at<'a>(
    dialect: Dialect,
    sql: &str,
    offset: usize,
    index: &'a ObjectIndex,
    connection: &str,
) -> Option<&'a ObjectPath> {
    let found = name_at(dialect, sql, offset).filter(|found| found.parts <= 2)?;
    let tables = statement_at_as(dialect, sql, offset)
        .map(|statement| table_references_as(dialect, statement.text))
        .unwrap_or_default();
    let aliased = |alias: &str| {
        let table = named(dialect, &tables, called, alias)?;
        let schema = table.schema.as_ref().map(|schema| schema.name.as_str());
        index.named(connection, schema, &table.table.name)
    };
    let name = &found.name.name;
    match &found.qualifier {
        Some(qualifier) => index
            .named(connection, Some(&qualifier.name), name)
            .or_else(|| aliased(&qualifier.name)),
        None => aliased(name).or_else(|| index.named(connection, None, name)),
    }
}

/// What the statement calls the table. An alias hides the table's own name.
fn called(table: &TableReference) -> Option<&str> {
    Some(&table.alias.as_ref().unwrap_or(&table.table).name)
}

#[cfg(test)]
mod tests {
    use df_driver_api::{SchemaObjects, TableEntry};

    use super::*;

    fn schema(tables: &[&str]) -> SchemaObjects {
        SchemaObjects {
            tables: tables
                .iter()
                .map(|name| TableEntry {
                    name: (*name).into(),
                    ..TableEntry::default()
                })
                .collect(),
            ..SchemaObjects::default()
        }
    }

    /// The definition, as `schema.name`, of the name at the caret, which `|` marks.
    fn found(dialect: Dialect, marked: &str, index: &ObjectIndex) -> Option<String> {
        let offset = marked.find('|').unwrap_or(0);
        let path = definition_at(dialect, &marked.replacen('|', "", 1), offset, index, "shop")?;
        Some(format!("{}.{}", path.schema, path.name))
    }

    #[test]
    fn a_name_an_alias_and_its_columns_lead_to_the_table() {
        let (archive, public) = (schema(&["orders", "old"]), schema(&["orders", "Odd Name"]));
        let other = schema(&["missing"]);
        let index = ObjectIndex::new([
            ("shop", vec![("archive", &archive), ("public", &public)]),
            // Its objects are never the answer, though a name fits.
            ("other", vec![("public", &other)]),
        ]);
        // `|` is where the caret is.
        for (marked, expected) in [
            ("select * from ord|ers", Some("public.orders")),
            ("select * from archive.orders|", Some("archive.orders")),
            ("select * from ARCHIVE.|Orders", Some("archive.orders")),
            ("select * from arch|ive.orders", Some("archive.archive")),
            ("select o.i|d from archive.orders o", Some("archive.orders")),
            ("select |o.id from archive.orders o", Some("archive.orders")),
            ("select orders.id| from old orders", Some("archive.old")),
            ("select * from \"Odd| Name\"", Some("public.Odd Name")),
            ("select 1; select x.id| from old x", Some("archive.old")),
            ("select o|.id from old x; select 1 from orders o", None),
            ("sel|ect * from orders", None),
            ("select * from missing|", None),
            ("select  |  1", None),
            ("", None),
        ] {
            assert_eq!(
                found(Dialect::Postgres, marked, &index).as_deref(),
                expected,
                "{marked}"
            );
        }
    }

    #[test]
    fn names_are_read_by_the_rules_of_the_engine() {
        let sales = schema(&["Order Lines", "orders", "Orders"]);
        // Only a server that tells case apart has both.
        let (upper, lower) = (schema(&["Stock"]), schema(&["stock"]));
        let index = ObjectIndex::new([(
            "shop",
            vec![("Sales", &sales), ("Shop", &upper), ("shop", &lower)],
        )]);
        let (mysql, mssql) = (Dialect::MySql, Dialect::SqlServer);
        for (dialect, marked, expected) in [
            (
                mysql,
                "select 1 from `Sales`.`Order| Lines`",
                Some("Sales.Order Lines"),
            ),
            (
                mysql,
                "select l.i|d from sales.`order lines` L",
                Some("Sales.Order Lines"),
            ),
            (
                mysql,
                "select 1 # it's\n from `Sales`.Ord|ers",
                Some("Sales.Orders"),
            ),
            (mysql, "select 1 from shop.Sto|ck", Some("shop.stock")),
            (mysql, "select 1 from Shop.sto|ck", Some("Shop.Stock")),
            (mysql, "select 1 from `Sales`.`mis|sing`", None),
            (
                mssql,
                "select 1 from [Sales].[Order| Lines]",
                Some("Sales.Order Lines"),
            ),
            (
                mssql,
                "select [L].i|d from SALES.[ORDER LINES] as l",
                Some("Sales.Order Lines"),
            ),
            (mssql, "select 1 from sales.ord|ers", Some("Sales.orders")),
            (mssql, "select 1 from [Sales].[mis|sing]", None),
            // Another database's table, though this one has the same schema and name.
            (mssql, "select 1 from other.sales.ord|ers", None),
            (mssql, "select 1 from [other].[sales].[ord|ers]", None),
            (mssql, "select 1 from srv.other.sales.ord|ers", None),
            (mssql, "select 1 from other.sa|les.orders", None),
            (mssql, "select 1 from other..ord|ers", None),
            (
                Dialect::Postgres,
                "select 1 from \"Sales\".ord|ers",
                Some("Sales.orders"),
            ),
        ] {
            assert_eq!(
                found(dialect, marked, &index).as_deref(),
                expected,
                "{marked}"
            );
        }
    }
}

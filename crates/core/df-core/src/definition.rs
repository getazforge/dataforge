//! "Go to definition": the listed object that a name in a SQL text stands for. Nothing is
//! read from the server.

use df_sql::references::{TableReference, name_at, table_references};
use df_sql::statement_at;

use crate::{ObjectIndex, ObjectPath};

/// The object of `connection` named at `offset`, a byte offset of `sql`. An alias, or a
/// column behind one, gives its table. `None` for a name that no listed schema has.
pub fn definition_at<'a>(
    sql: &str,
    offset: usize,
    index: &'a ObjectIndex,
    connection: &str,
) -> Option<&'a ObjectPath> {
    let found = name_at(sql, offset)?;
    let tables = statement_at(sql, offset)
        .map(|statement| table_references(statement.text))
        .unwrap_or_default();
    let aliased = |alias: &str| {
        let table = tables.iter().find(|table| goes_by(table, alias))?;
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

/// Whether the statement calls the table `name`. An alias hides the table's own name.
fn goes_by(table: &TableReference, name: &str) -> bool {
    table.alias.as_ref().unwrap_or(&table.table).name == name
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
            let offset = marked.find('|').unwrap_or(0);
            let found = definition_at(&marked.replacen('|', "", 1), offset, &index, "shop");
            let found = found.map(|path| format!("{}.{}", path.schema, path.name));
            assert_eq!(found.as_deref(), expected, "{marked}");
        }
    }
}

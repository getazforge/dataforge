//! What the editor offers at the caret (DG-EDT-004): the columns of a table after its
//! alias or its name and a dot, the tables and views of a schema after its name and a
//! dot, the tables to join after `join`, and the tables to read after `from`. MongoDB's
//! expressions have their own.

mod documents;
mod from;
mod join;
mod resolve;
mod schema;

use df_sql::quote;
use df_sql::references::{from_site, join_site, qualifier_at, table_references};
use df_sql::statement_at;

use self::resolve::{CurrentSchema, is_alias_or_table, schema_of};
use crate::{CoreError, Explorer};
pub use df_driver_mongodb::database;
pub use documents::complete_documents;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub kind: SuggestionKind,
    /// The text that accepting the suggestion puts at the caret.
    pub insert: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Column {
        type_name: String,
    },
    /// A table with its alias and the `on` condition of a foreign key.
    Join,
    Table,
    View,
    MaterializedView,
    /// A MongoDB collection or view.
    Collection,
    /// A method of the MongoDB shell.
    Method,
}

/// The suggestions for a caret at byte `caret` of `text`. After `join`, the tables that a
/// foreign key connects to the query, then the other tables of its schemas and of
/// `current_schema`. After `from`, the tables of every schema. In both, those of
/// `current_schema`, the tab's, come first. After a dot, the columns in table order when
/// the word before it is an alias or a table of the statement, else the tables, views and
/// materialized views of the schema it names, or none. A table written without its schema
/// is that of `current_schema`. All come from the explorer's cache, which loads on first
/// use.
pub async fn complete(
    text: &str,
    caret: usize,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let statement = statement_at(text, caret).map_or("", |s| s.text);
    if let Some(site) = join_site(text, caret) {
        return join::suggest(&site, statement, current_schema, explorer).await;
    }
    if from_site(text, caret) {
        return from::suggest(current_schema, explorer).await;
    }
    let Some(word) = qualifier_at(text, caret) else {
        return Ok(Vec::new());
    };
    let references = table_references(statement);
    if !is_alias_or_table(&references, &word.name) {
        return schema::suggest(&word.name, explorer).await;
    }
    // Only a statement that leaves a schema out needs the current one's tables.
    let current = match current_schema {
        Some(name) if references.iter().any(|r| r.schema.is_none()) => {
            let tables = &explorer.schema(name).await?.tables;
            let names = tables.iter().map(|t| t.name.clone());
            Some(CurrentSchema::new(name, names, statement))
        }
        _ => None,
    };
    let Some((schema, table)) = table_before_dot(text, caret, current.as_ref()) else {
        return Ok(Vec::new());
    };
    let details = explorer.table(&schema, &table).await?;
    Ok(details
        .columns
        .iter()
        .map(|column| Suggestion {
            name: column.name.clone(),
            kind: SuggestionKind::Column {
                type_name: column.type_name.clone(),
            },
            insert: quote::ident(&column.name).into_owned(),
        })
        .collect())
}

/// A sort key: `false`, which sorts first, for a table of the current schema.
fn outside(schema: &str, current_schema: Option<&str>) -> bool {
    current_schema != Some(schema)
}

/// The `(schema, table)` that the word before the dot stands for in the caret's
/// statement: an alias first, then a table's own name.
fn table_before_dot(
    text: &str,
    caret: usize,
    current: Option<&CurrentSchema<'_>>,
) -> Option<(String, String)> {
    let word = qualifier_at(text, caret)?.name;
    let references = table_references(statement_at(text, caret)?.text);
    let reference = references
        .iter()
        .find(|r| r.alias.as_ref().is_some_and(|alias| alias.name == word))
        .or_else(|| {
            references
                .iter()
                .find(|r| r.table.name == word && schema_of(r, current).is_some())
        })?;
    let schema = schema_of(reference, current)?;
    Some((schema.to_owned(), reference.table.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_word_before_the_dot_to_a_table_of_the_statement() {
        let categories = Some("catalog.categories");
        // `|` marks the caret.
        let cases = [
            ("select c.| from catalog.categories c", categories),
            (
                "select * from catalog.categories as c where c.|",
                categories,
            ),
            ("select categories.| from catalog.categories", categories),
            ("select categories.| from catalog.categories c", categories),
            (
                "select catalog.categories.| from catalog.categories",
                categories,
            ),
            (
                "select \"C\".| from \"Sales\".\"Order Lines\" \"C\"",
                Some("Sales.Order Lines"),
            ),
            (
                "select C.| from CATALOG.Categories c",
                Some("catalog.categories"),
            ),
            // An alias wins over another table's name.
            ("select b.| from s.b join s.a b on true", Some("s.a")),
            // Only the caret's statement counts.
            (
                "select * from s.a x; select x.| from s.b x; select * from s.c x",
                Some("s.b"),
            ),
            ("select * from s.a x; select x.|", None),
            ("select x.|; select * from s.a x", None),
            // Nothing to resolve to.
            ("select z.| from catalog.categories c", None),
            ("select \"c\".| from catalog.categories \"C\"", None),
            ("select categories.| from categories", None),
            ("select c.| from categories c", None),
            ("select c| from catalog.categories c", None),
            ("select c.id| from catalog.categories c", None),
        ];
        for (marked, expected) in cases {
            let caret = marked.find('|').expect("every case marks its caret");
            let text = marked.replacen('|', "", 1);
            let table = table_before_dot(&text, caret, None).map(|(s, t)| format!("{s}.{t}"));
            assert_eq!(table.as_deref(), expected, "{marked}");
        }
    }

    #[test]
    fn resolves_a_table_written_without_its_schema_to_the_current_one() {
        let orders = Some("sales.orders");
        // The current schema has `orders`, `Order Lines` and `totals`. `|` marks the caret.
        let cases = [
            ("select o.| from orders o", orders),
            ("select orders.| from orders", orders),
            ("select o.| from Orders as o", orders),
            (
                "select l.| from \"Order Lines\" l",
                Some("sales.Order Lines"),
            ),
            (
                "select \"Order Lines\".| from \"Order Lines\"",
                Some("sales.Order Lines"),
            ),
            // A written schema stays.
            ("select o.| from archive.orders o", Some("archive.orders")),
            // The current schema does not have it.
            ("select i.| from invoices i", None),
            ("select o.| from \"Orders\" o", None),
            (
                "select invoices.| from invoices join archive.invoices i on true",
                Some("archive.invoices"),
            ),
            // The statement's own `with` takes the name.
            ("with orders as (select 1) select o.| from orders o", None),
            (
                "with totals as (select 1) select totals.| from totals",
                None,
            ),
            (
                "with totals as (select 1) select o.| from orders o, totals",
                orders,
            ),
            (
                "with orders as (select 1) select 1; select o.| from orders o",
                orders,
            ),
        ];
        for (marked, expected) in cases {
            let caret = marked.find('|').expect("every case marks its caret");
            let text = marked.replacen('|', "", 1);
            let statement = statement_at(&text, caret).map_or("", |s| s.text);
            let tables = ["orders", "Order Lines", "totals"].map(str::to_owned);
            let current = CurrentSchema::new("sales", tables, statement);
            let table = table_before_dot(&text, caret, Some(&current));
            let table = table.map(|(s, t)| format!("{s}.{t}"));
            assert_eq!(table.as_deref(), expected, "{marked}");
        }
    }
}

//! What the editor offers at the caret (DG-EDT-004): the columns of a table after its
//! alias or its name and a dot, the tables to join after `join`, and the tables to read
//! after `from`.

mod from;
mod join;

use df_sql::quote;
use df_sql::references::{from_site, join_site, qualifier_at, table_references};
use df_sql::statement_at;

use crate::{CoreError, Explorer};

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
}

/// The suggestions for a caret at byte `caret` of `text`. After `join`, the tables that a
/// foreign key connects to the query, then the other tables of its schemas and of
/// `current_schema`. After `from`, the tables of every schema. In both, those of
/// `current_schema`, the tab's, come first. After a dot, the columns in table order, or
/// none when the word before it does not stand for a table of the statement. All come
/// from the explorer's cache, which loads on first use.
pub async fn complete(
    text: &str,
    caret: usize,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    if let Some(site) = join_site(text, caret) {
        return join::suggest(&site, current_schema, explorer).await;
    }
    if from_site(text, caret) {
        return from::suggest(current_schema, explorer).await;
    }
    let Some((schema, table)) = table_before_dot(text, caret) else {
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
/// statement: an alias first, then a table's own name. A table written without its
/// schema depends on the search path, so it does not resolve.
fn table_before_dot(text: &str, caret: usize) -> Option<(String, String)> {
    let word = qualifier_at(text, caret)?.name;
    let mut references = table_references(statement_at(text, caret)?.text);
    let at = references
        .iter()
        .position(|r| r.alias.as_ref().is_some_and(|alias| alias.name == word))
        .or_else(|| {
            references
                .iter()
                .position(|r| r.schema.is_some() && r.table.name == word)
        })?;
    let reference = references.swap_remove(at);
    Some((reference.schema?.name, reference.table.name))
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
            let table = table_before_dot(&text, caret).map(|(s, t)| format!("{s}.{t}"));
            assert_eq!(table.as_deref(), expected, "{marked}");
        }
    }
}

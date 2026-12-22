//! What the editor offers at the caret. For now, the columns of a table after its alias
//! or its name and a dot (DG-EDT-004).

use df_sql::references::{qualifier_at, table_references};
use df_sql::statement_at;

use crate::{CoreError, Explorer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub type_name: String,
}

/// The suggestions for a caret at byte `caret` of `text`, in table order; none when the
/// word before the dot does not stand for a table of the statement. The columns come
/// from the explorer's cache, which loads them on first use.
pub async fn complete(
    text: &str,
    caret: usize,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let Some((schema, table)) = table_before_dot(text, caret) else {
        return Ok(Vec::new());
    };
    let details = explorer.table(&schema, &table).await?;
    Ok(details
        .columns
        .iter()
        .map(|column| Suggestion {
            name: column.name.clone(),
            type_name: column.type_name.clone(),
        })
        .collect())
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

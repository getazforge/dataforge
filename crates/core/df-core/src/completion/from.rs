//! The tables to offer after `from`, those of the tab's current schema first.

use df_sql::Dialect;

use super::resolve::{CurrentSchema, offered_name};
use super::{Suggestion, SuggestionKind, outside};
use crate::{CoreError, Explorer};

pub(super) async fn suggest(
    dialect: Dialect,
    statement: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let mut tables = Vec::new();
    for schema in explorer.cached_schemas().await? {
        let objects = explorer.schema(&schema).await?;
        tables.extend(
            objects
                .tables
                .iter()
                .map(|table| (schema.clone(), table.name.clone())),
        );
    }
    Ok(offer(dialect, statement, current_schema, tables))
}

/// `(schema, name)` pairs as suggestions. A name is inserted with its schema, so the
/// statement means the same in any tab, except where [`offered_name`] leaves it out.
fn offer(
    dialect: Dialect,
    statement: &str,
    current_schema: Option<&str>,
    mut tables: Vec<(String, String)>,
) -> Vec<Suggestion> {
    // Stable: otherwise the order of the schemas and their tables is kept.
    tables.sort_by_key(|(schema, _)| outside(schema, current_schema));
    let current = current_schema.map(|current| {
        let names = tables.iter().filter(|(schema, _)| schema == current);
        CurrentSchema::new(
            dialect,
            current,
            names.map(|(_, name)| name.clone()),
            statement,
        )
    });
    tables
        .into_iter()
        .map(|(schema, name)| Suggestion {
            insert: offered_name(dialect, current.as_ref(), &schema, &name),
            name,
            kind: SuggestionKind::Table,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_the_current_schema_first() {
        let tables = [
            "audit.log",
            "public.orders",
            "sales.customers",
            "sales.orders",
        ];
        let cases = [
            (None, "audit.log public.orders sales.customers sales.orders"),
            (
                Some("sales"),
                "sales.customers sales.orders audit.log public.orders",
            ),
            // `orders` is in both schemas: the current one's comes first.
            (
                Some("public"),
                "public.orders audit.log sales.customers sales.orders",
            ),
            (
                Some("empty"),
                "audit.log public.orders sales.customers sales.orders",
            ),
        ];
        for (current, expected) in cases {
            let tables = tables
                .iter()
                .filter_map(|t| t.split_once('.'))
                .map(|(schema, name)| (schema.to_owned(), name.to_owned()))
                .collect();
            let offered: Vec<String> = offer(Dialect::Postgres, "", current, tables)
                .into_iter()
                .map(|s| s.insert)
                .collect();
            assert_eq!(offered.join(" "), expected, "{current:?}");
        }
    }
}

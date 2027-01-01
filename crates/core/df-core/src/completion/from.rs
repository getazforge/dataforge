//! The tables to offer after `from`, and after the words that write one, those of the tab's
//! current schema first.

use df_driver_api::SchemaObjects;
use df_sql::Dialect;

use super::resolve::{CurrentSchema, offered_name};
use super::{Suggestion, SuggestionKind, outside};
use crate::{CoreError, Explorer};

/// A name of a schema, as `(schema, name, kind)`.
type Object = (String, String, SuggestionKind);

/// `views` adds them, for a statement that can write one.
pub(super) async fn suggest(
    dialect: Dialect,
    views: bool,
    statement: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let tables = in_every_schema(explorer, |objects| {
        let tables = objects.tables.iter().map(|table| &table.name);
        let tables = tables.map(|name| (name.clone(), SuggestionKind::Table));
        let views = objects.views.iter().filter(|_| views);
        let views = views.map(|name| (name.clone(), SuggestionKind::View));
        tables.chain(views).collect()
    })
    .await?;
    Ok(offer(dialect, statement, current_schema, tables))
}

/// What `pick` takes from the objects of each schema.
pub(super) async fn in_every_schema(
    explorer: &mut Explorer,
    pick: impl Fn(&SchemaObjects) -> Vec<(String, SuggestionKind)>,
) -> Result<Vec<Object>, CoreError> {
    let mut found = Vec::new();
    for schema in explorer.cached_schemas().await? {
        let picked = pick(explorer.schema(&schema).await?);
        found.extend(
            picked
                .into_iter()
                .map(|(name, kind)| (schema.clone(), name, kind)),
        );
    }
    Ok(found)
}

/// Objects as suggestions. A name is inserted with its schema, so the statement means the
/// same in any tab, except where [`offered_name`] leaves it out.
pub(super) fn offer(
    dialect: Dialect,
    statement: &str,
    current_schema: Option<&str>,
    mut objects: Vec<Object>,
) -> Vec<Suggestion> {
    // Stable: otherwise the order of the schemas and their objects is kept.
    objects.sort_by_key(|(schema, ..)| outside(schema, current_schema));
    let current = current_schema.map(|current| {
        let names = objects.iter().filter(|(schema, ..)| schema == current);
        CurrentSchema::new(
            dialect,
            current,
            names.map(|(_, name, _)| name.clone()),
            statement,
        )
    });
    objects
        .into_iter()
        .map(|(schema, name, kind)| Suggestion {
            insert: offered_name(dialect, current.as_ref(), &schema, &name),
            name,
            kind,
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
                .map(|(schema, name)| (schema.to_owned(), name.to_owned(), SuggestionKind::Table))
                .collect();
            let offered: Vec<String> = offer(Dialect::Postgres, "", current, tables)
                .into_iter()
                .map(|s| s.insert)
                .collect();
            assert_eq!(offered.join(" "), expected, "{current:?}");
        }
    }
}

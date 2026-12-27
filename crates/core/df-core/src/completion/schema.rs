//! The tables and views to offer after a schema's name and a dot.

use df_sql::quote;

use super::{Suggestion, SuggestionKind};
use crate::{CoreError, Explorer};

/// The tables, then the views, then the materialized views of the schema `name`, or
/// nothing when the explorer lists no schema of that name. The schema is already typed,
/// so only the object's own name is inserted.
pub(super) async fn suggest(
    name: &str,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    if !explorer.cached_schemas().await?.iter().any(|s| s == name) {
        return Ok(Vec::new());
    }
    let objects = explorer.schema(name).await?;
    let tables = objects
        .tables
        .iter()
        .map(|t| (&t.name, SuggestionKind::Table));
    let views = objects.views.iter().map(|v| (v, SuggestionKind::View));
    let materialized = objects
        .materialized_views
        .iter()
        .map(|v| (v, SuggestionKind::MaterializedView));
    Ok(tables
        .chain(views)
        .chain(materialized)
        .map(|(name, kind)| Suggestion {
            name: name.clone(),
            kind,
            insert: quote::ident(name).into_owned(),
        })
        .collect())
}

#[cfg(test)]
mod tests;

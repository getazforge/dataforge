//! The tables and views to offer after a schema's name and a dot.

use df_sql::Dialect;

use super::resolve::named;
use super::{Suggestion, SuggestionKind};
use crate::grid::quoting::quote_for;
use crate::schema::engine_of;
use crate::{CoreError, Explorer};

/// The tables, then the views, then the materialized views of the schema `name`, or
/// nothing when the explorer lists no schema of that name. The schema is already typed,
/// so only the object's own name is inserted.
pub(super) async fn suggest(
    dialect: Dialect,
    name: &str,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let schemas = explorer.cached_schemas().await?;
    let Some(name) = named(dialect, &schemas, |schema| Some(schema), name) else {
        return Ok(Vec::new());
    };
    let quote = quote_for(engine_of(dialect));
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
            insert: quote(name).into_owned(),
        })
        .collect())
}

#[cfg(test)]
mod tests;

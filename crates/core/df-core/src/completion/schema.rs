//! What to offer after a schema's name and a dot.

use df_driver_api::RoutineKind;
use df_sql::Dialect;
use df_sql::quote::ident_for;

use super::resolve::named;
use super::{Suggestion, SuggestionKind, routines};
use crate::{CoreError, Explorer};

/// The tables, then the views, then the materialized views of the schema `name`, or
/// nothing when the explorer lists no schema of that name. Where `routine` is a function
/// its functions follow, and where it is a procedure only those can go. The schema is
/// already typed, so only the object's own name is inserted.
pub(super) async fn suggest(
    dialect: Dialect,
    name: &str,
    routine: Option<RoutineKind>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let schemas = explorer.cached_schemas().await?;
    let Some(name) = named(dialect, &schemas, |schema| Some(schema), name) else {
        return Ok(Vec::new());
    };
    let objects = explorer.schema(name).await?;
    let mut found: Vec<(String, SuggestionKind)> = Vec::new();
    if routine != Some(RoutineKind::Procedure) {
        let tables = objects.tables.iter().map(|t| &t.name);
        found.extend(tables.map(|name| (name.clone(), SuggestionKind::Table)));
        let views = objects.views.iter();
        found.extend(views.map(|name| (name.clone(), SuggestionKind::View)));
        let materialized = objects.materialized_views.iter();
        found.extend(materialized.map(|name| (name.clone(), SuggestionKind::MaterializedView)));
    }
    if let Some(kind) = routine {
        found.extend(routines::of_kind(objects, kind));
    }
    Ok(found
        .into_iter()
        .map(|(name, kind)| Suggestion {
            insert: ident_for(dialect, &name).into_owned(),
            name,
            kind,
        })
        .map(|found| routines::called(dialect, found))
        .collect())
}

#[cfg(test)]
mod tests;

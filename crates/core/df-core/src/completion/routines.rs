//! Functions where an expression goes, procedures where a call does.

use df_driver_api::{RoutineKind, SchemaObjects};
use df_sql::Dialect;

use super::from::{in_every_schema, offer};
use super::{Suggestion, SuggestionKind};
use crate::{CoreError, Explorer};

/// The routines of `kind` of every schema.
pub(super) async fn suggest(
    dialect: Dialect,
    kind: RoutineKind,
    statement: &str,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let routines = in_every_schema(explorer, |objects| of_kind(objects, kind)).await?;
    let offered = offer(dialect, statement, current_schema, routines);
    Ok(offered
        .into_iter()
        .map(|found| called(dialect, found))
        .collect())
}

/// The names of the schema's routines of `kind`, once each: overloads share theirs, and
/// are listed together.
pub(super) fn of_kind(objects: &SchemaObjects, kind: RoutineKind) -> Vec<(String, SuggestionKind)> {
    let offered = match kind {
        RoutineKind::Function => SuggestionKind::Function,
        RoutineKind::Procedure => SuggestionKind::Procedure,
    };
    let mut names: Vec<&String> = objects
        .routines
        .iter()
        .filter(|routine| routine.kind == kind)
        .map(|routine| &routine.name)
        .collect();
    names.dedup();
    names
        .into_iter()
        .map(|name| (name.clone(), offered.clone()))
        .collect()
}

/// A routine is inserted with its parenthesis open, but for a procedure of SQL Server,
/// whose `exec` takes the arguments without one.
pub(super) fn called(dialect: Dialect, mut suggestion: Suggestion) -> Suggestion {
    let opens = match suggestion.kind {
        SuggestionKind::Function => true,
        SuggestionKind::Procedure => dialect != Dialect::SqlServer,
        _ => false,
    };
    if opens {
        suggestion.insert.push('(');
    }
    suggestion
}

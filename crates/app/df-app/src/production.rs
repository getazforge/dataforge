//! What is asked before something is written to a data source marked as production, and
//! before a statement changes a whole table anywhere.

mod dialog;
#[cfg(test)]
mod tests;
mod typed_name;

use df_core::connection::Environment;
use df_core::query;
use df_driver_api::Engine;
use df_sql::{Statement, mongo};
use gpui_kit::App;

use crate::source_label;
pub use dialog::{Question, ask};
pub use typed_name::TypedName;

/// What makes a statement that starts by reading write after all.
const CHANGES: [&str; 6] = ["insert", "update", "delete", "merge", "into", "analyze"];

/// Whether writing to `source` is asked about first.
pub fn is_production(source: &str, cx: &App) -> bool {
    source_label::of(source, cx).environment == Some(Environment::Production)
}

/// Whether running `script` may change something. What cannot be told to only read counts
/// as a write: a question too many costs less than one too few.
pub fn may_write(engine: Engine, script: &str) -> bool {
    let statements = query::split(engine, script);
    match engine {
        Engine::MongoDb => statements.iter().any(|one| mongo::may_write(one.text)),
        _ => statements.iter().any(statement_may_write),
    }
}

fn statement_may_write(statement: &Statement) -> bool {
    match statement.first_keyword().as_deref() {
        Some("select" | "with" | "explain") => statement
            .leading_tokens(usize::MAX)
            .iter()
            .any(|token| CHANGES.contains(&token.as_str())),
        Some(
            "show" | "describe" | "desc" | "values" | "table" | "use" | "set" | "begin" | "start"
            | "commit" | "end" | "rollback" | "savepoint" | "release",
        ) => false,
        _ => true,
    }
}

/// What is asked before `script` runs on `source`, if anything: on production about every
/// write, and anywhere about a statement that updates or deletes without a `where`, or
/// empties a table.
pub fn question(source: &str, engine: Engine, script: &str, cx: &App) -> Option<Question> {
    let production = is_production(source, cx);
    let mut losing = query::losses(engine, script);
    if production {
        let asks = !losing.is_empty() || may_write(engine, script);
        let losses = losing.into_iter().flat_map(|(_, losses)| losses).collect();
        return asks.then(|| Question::production(source, script.to_owned()).about(losses));
    }
    // Off production, dropping something takes no more than the statement.
    for (_, losses) in &mut losing {
        losses.retain(|loss| !loss.is_drop());
    }
    losing.retain(|(_, losses)| !losses.is_empty());
    if losing.is_empty() {
        return None;
    }
    let statements: Vec<_> = losing.iter().map(|(statement, _)| statement.text).collect();
    let statements = statements.join(";\n");
    let losses = losing.into_iter().flat_map(|(_, losses)| losses).collect();
    Some(Question::anywhere(source, statements).about(losses))
}

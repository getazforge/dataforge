//! Where a script's statements are, by its engine: SQL ends them with `;`, and Redis has
//! one command per line.

use df_driver_api::Engine;
use df_sql::{Loss, Statement, command_line};

use crate::schema::dialect;

pub fn split(engine: Engine, script: &str) -> Vec<Statement<'_>> {
    match engine {
        Engine::Redis => command_line::split(script),
        _ => df_sql::split(script),
    }
}

/// The statement a console runs for a caret at byte `offset`.
pub fn statement_at(engine: Engine, script: &str, offset: usize) -> Option<Statement<'_>> {
    match engine {
        Engine::Redis => command_line::line_at(script, offset),
        _ => df_sql::statement_at(script, offset),
    }
}

/// The statements of `script` that change every row of a table, or empty or drop an
/// object, with what each takes away. An engine without SQL has none.
pub fn losses(engine: Engine, script: &str) -> Vec<(Statement<'_>, Vec<Loss>)> {
    let Ok(dialect) = dialect::of(engine) else {
        return Vec::new();
    };
    split(engine, script)
        .into_iter()
        .map(|statement| {
            let losses = df_sql::losses(dialect, statement.text);
            (statement, losses)
        })
        .filter(|(_, losses)| !losses.is_empty())
        .collect()
}

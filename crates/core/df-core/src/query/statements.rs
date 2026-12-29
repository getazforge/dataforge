//! Where a script's statements are, by its engine: SQL ends them with `;`, and Redis has
//! one command per line.

use df_driver_api::Engine;
use df_sql::{Statement, command_line};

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

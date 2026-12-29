//! Where a script's statements are, by its engine: SQL ends them with `;`, Redis has
//! one command per line, and a MongoDB expression also ends with its line.

use df_driver_api::Engine;
use df_sql::{Loss, Statement, command_line, mongo};

use crate::schema::dialect;

pub fn split(engine: Engine, script: &str) -> Vec<Statement<'_>> {
    match (engine, dialect::of(engine)) {
        (_, Ok(dialect)) => df_sql::split_as(dialect, script),
        (Engine::Redis, _) => command_line::split(script),
        _ => mongo::split(script),
    }
}

/// The statement a console runs for a caret at byte `offset`.
pub fn statement_at(engine: Engine, script: &str, offset: usize) -> Option<Statement<'_>> {
    match (engine, dialect::of(engine)) {
        (_, Ok(dialect)) => df_sql::statement_at_as(dialect, script, offset),
        (Engine::Redis, _) => command_line::line_at(script, offset),
        _ => mongo::statement_at(script, offset),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losses_are_listed_by_statement_and_only_for_sql() {
        let script = "select 1; delete from a; update b set x = 1 where y = 2";
        let losing = losses(Engine::MariaDb, script);
        assert_eq!(losing.len(), 1);
        assert_eq!(losing[0].0.text, "delete from a");
        assert_eq!(losing[0].1[0].to_string(), "Delete every row of a");

        assert!(losses(Engine::Redis, script).is_empty());
        assert!(losses(Engine::MongoDb, script).is_empty());
    }
}

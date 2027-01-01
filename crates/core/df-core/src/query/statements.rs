//! Where a script's statements are, by its engine: SQL ends them with `;`, Redis has
//! one command per line, and a MongoDB expression also ends with its line.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::{Dialect, Loss, Statement, command_line, mongo};

use crate::CoreError;
use crate::schema::dialect;

pub fn split(engine: Engine, script: &str) -> Vec<Statement<'_>> {
    match (engine, dialect::of(engine)) {
        (_, Ok(dialect)) => df_sql::split_as(dialect, script),
        (Engine::Redis, _) => command_line::split(script),
        _ => mongo::split(script),
    }
}

/// The 1-based line of byte `offset` of `script`, and the character of it.
pub fn line_and_column(script: &str, offset: usize) -> (usize, usize) {
    let before = &script[..offset];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let line = before.matches('\n').count() + 1;
    (line, before[line_start..].chars().count() + 1)
}

/// The statement a console runs for a caret at byte `offset`.
pub fn statement_at(engine: Engine, script: &str, offset: usize) -> Option<Statement<'_>> {
    match (engine, dialect::of(engine)) {
        (_, Ok(dialect)) => df_sql::statement_at_as(dialect, script, offset),
        (Engine::Redis, _) => command_line::line_at(script, offset),
        _ => mongo::statement_at(script, offset),
    }
}

/// The names of the `:name` parameters of `script` whose values a run needs, each once,
/// in the order they appear. Redis and MongoDB bind none, and say so.
pub fn parameters(engine: Engine, script: &str) -> Result<Vec<String>, CoreError> {
    if let Ok(dialect) = dialect::of(engine) {
        return Ok(df_sql::parameters(dialect, script));
    }
    // In an object a name is bound where a value goes; `{a :true}` is not that.
    let after: &[&str] = match engine {
        Engine::Redis => &[],
        _ => &[":", "(", "[", ","],
    };
    let lone = split(engine, script)
        .iter()
        .any(|statement| df_sql::has_lone_parameter(statement.text, after));
    match lone {
        true => Err(CoreError::CannotBind(engine)),
        false => Ok(Vec::new()),
    }
}

/// Whether running `script` may change something. Every Redis command counts as one that
/// does.
pub fn may_write(engine: Engine, script: &str) -> bool {
    match (engine, dialect::of(engine)) {
        (_, Ok(dialect)) => df_sql::may_write(dialect, script),
        (Engine::MongoDb, _) => split(engine, script)
            .iter()
            .any(|statement| mongo::may_write(statement.text)),
        _ => !split(engine, script).is_empty(),
    }
}

/// `statement` without the passwords in it, for what keeps its text.
pub(crate) fn mask_secrets(engine: Engine, statement: &str) -> Cow<'_, str> {
    match engine {
        Engine::Redis => mask_command(statement),
        // Its strings are quoted as MySQL's.
        _ => df_sql::mask_secrets(dialect::of(engine).unwrap_or(Dialect::MySql), statement),
    }
}

/// A Redis command that can carry a password keeps its name only.
fn mask_command(command: &str) -> Cow<'_, str> {
    const CARRIERS: [&str; 5] = ["auth", "hello", "acl", "config", "migrate"];
    const MARKS: [&str; 3] = ["auth", "pass", "setuser"];
    let first = command.split_whitespace().next().unwrap_or_default();
    let name = first.trim_matches(['"', '\'']).to_ascii_lowercase();
    let lower = command.to_ascii_lowercase();
    if CARRIERS.contains(&name.as_str()) && MARKS.iter().any(|mark| lower.contains(mark)) {
        format!("{first} ***").into()
    } else {
        command.into()
    }
}

/// The statements of `script` that change every row of a table, or empty or drop an
/// object, with what each takes away; on MongoDB, documents of a collection. Redis has none.
pub fn losses(engine: Engine, script: &str) -> Vec<(Statement<'_>, Vec<Loss>)> {
    let dialect = dialect::of(engine).ok();
    split(engine, script)
        .into_iter()
        .map(|statement| {
            let losses = match dialect {
                Some(dialect) => df_sql::losses(dialect, statement.text),
                None if engine == Engine::MongoDb => mongo::losses(statement.text),
                None => Vec::new(),
            };
            (statement, losses)
        })
        .filter(|(_, losses)| !losses.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_surely_reads_is_not_a_write() {
        assert!(!may_write(Engine::MariaDb, "select 1"));
        assert!(may_write(Engine::Redis, "set k v"));
        assert!(may_write(Engine::MongoDb, "db.a.drop()"));
        assert!(!may_write(Engine::MongoDb, "db.a.find()"));
        assert!(!may_write(Engine::Redis, " \n"));
    }

    #[test]
    fn a_password_in_a_statement_is_masked_on_every_engine() {
        for (engine, statement, masked) in [
            (Engine::Redis, "AUTH ann hunter2", "AUTH ***"),
            (Engine::Redis, "acl setuser ann >hunter2", "acl ***"),
            (
                Engine::Redis,
                "config set requirepass hunter2",
                "config ***",
            ),
            (Engine::Redis, "get auth:1", "get auth:1"),
            (
                Engine::Redis,
                "config get maxmemory",
                "config get maxmemory",
            ),
            (
                Engine::MongoDb,
                "db.createUser({user: 'ann', pwd: \"hunter2\"})",
                "db.createUser({user: '***', pwd: '***'})",
            ),
            (
                Engine::Postgres,
                "alter role ann password 'hunter2'",
                "alter role ann password '***'",
            ),
            (Engine::Postgres, "select 'hunter2'", "select 'hunter2'"),
        ] {
            assert_eq!(mask_secrets(engine, statement), masked);
        }
    }

    #[test]
    fn losses_are_listed_by_statement_and_not_for_redis() {
        let script = "select 1; delete from a; update b set x = 1 where y = 2";
        let losing = losses(Engine::MariaDb, script);
        assert_eq!(losing.len(), 1);
        assert_eq!(losing[0].0.text, "delete from a");
        assert_eq!(losing[0].1[0].to_string(), "Delete every row of a");

        assert!(losses(Engine::Redis, script).is_empty());

        let script = "db.a.find()\ndb.a.deleteMany({})";
        let losing = losses(Engine::MongoDb, script);
        assert_eq!(losing.len(), 1);
        assert_eq!(losing[0].0.text, "db.a.deleteMany({})");
    }
}

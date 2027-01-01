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

/// How many statements [`at_caret`] offers on each side of a caret, and altogether.
const OFFERED: usize = 5;

/// What a caret says of which statement to run.
#[derive(Debug, PartialEq, Eq)]
pub enum AtCaret<'a> {
    /// It is on a line of this statement.
    On(Statement<'a>),
    /// It is on none: those around it, the nearest first, or nothing in a script
    /// without statements.
    Between(Vec<Statement<'a>>),
}

/// Reads a caret at byte `offset` by its line: a statement takes the lines from its first
/// to its last, or to its `;`. Of two on one line, the last that starts before the caret.
pub fn at_caret(engine: Engine, script: &str, offset: usize) -> AtCaret<'_> {
    let line_start = script[..offset].rfind('\n').map_or(0, |at| at + 1);
    let line_end = script[offset..]
        .find('\n')
        .map_or(script.len(), |at| offset + at);
    let end_of = |statement: &Statement| {
        let rest = script[statement.span.end..].trim_start();
        match rest.starts_with(';') {
            true => script.len() - rest.len() + 1,
            false => statement.span.end,
        }
    };

    let mut statements = split(engine, script);
    let first = statements.partition_point(|s| end_of(s) <= line_start);
    let on_line = statements[first..].partition_point(|s| s.span.start <= line_end);
    if on_line > 0 {
        let started = statements[first..first + on_line]
            .iter()
            .rposition(|s| s.span.start <= offset);
        return AtCaret::On(statements.swap_remove(first + started.unwrap_or(0)));
    }

    // None is on the line: `first` is the first statement below it.
    let lines = |from: usize, to: usize| script[from..to].matches('\n').count();
    let mut around: Vec<_> = statements
        .drain(first.saturating_sub(OFFERED)..statements.len().min(first + OFFERED))
        .collect();
    around.sort_by_cached_key(|s| match s.span.start < offset {
        true => lines(end_of(s), line_start),
        false => lines(line_end, s.span.start),
    });
    around.truncate(OFFERED);
    AtCaret::Between(around)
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
    fn a_caret_is_on_the_statement_of_its_line_or_between_statements() {
        // `|` is the caret.
        let read = |marked: &str| {
            let offset = marked.find('|').expect("a caret");
            let script = marked.replacen('|', "", 1);
            match at_caret(Engine::Postgres, &script, offset) {
                AtCaret::On(statement) => Ok(statement.text.to_owned()),
                AtCaret::Between(around) => {
                    Err(around.iter().map(|s| s.text.to_owned()).collect::<Vec<_>>())
                }
            }
        };
        let on = |text: &str| Ok(text.to_owned());
        let between = |texts: &[&str]| Err(texts.iter().map(|t| (*t).to_owned()).collect());

        assert_eq!(read("sel|ect 1;\nselect 2"), on("select 1"));
        assert_eq!(read("select 1;|\nselect 2"), on("select 1"));
        assert_eq!(read("select 1;\n  |  select 2"), on("select 2"));
        assert_eq!(read("select 1; |select 2"), on("select 2"));
        assert_eq!(read("select 1; | select 2"), on("select 1"));
        assert_eq!(read("select 1; -- one|"), on("select 1"));
        assert_eq!(read("select 1\n;|"), on("select 1"));
        assert_eq!(read("select\n|\n1"), on("select\n\n1"));
        let body = "create function f() returns int begin atomic\n select 1;\n\n end";
        assert_eq!(read(&body.replace("\n\n", "\n|\n")), on(body));

        assert_eq!(read("a;\n|\nb;\nc"), between(&["a", "b", "c"]));
        assert_eq!(read("a;\n\n\n|\nb;\nc"), between(&["b", "c", "a"]));
        assert_eq!(read("a;\nb;\n|"), between(&["b", "a"]));
        assert_eq!(read("|\na"), between(&["a"]));
        assert_eq!(
            read("1;2;3;4;5;6;7;\n|"),
            between(&["3", "4", "5", "6", "7"])
        );
        assert_eq!(read(" |\n-- nothing"), between(&[]));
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

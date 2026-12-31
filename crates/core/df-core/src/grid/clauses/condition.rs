//! A WHERE with one more condition, on the value of a cell.

use df_driver_api::{Column, Engine};
use df_sql::Code;
use df_sql::lexer::TokenKind;

use super::{closed, read};
use crate::grid::quoting::{quote_for, typed_literal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    NotEqual,
    IsNull,
    IsNotNull,
    Greater,
    Less,
}

/// `filter` and the comparison of `column` with `value`, which the null checks leave out.
/// What was typed stays, in parentheses where an `or` would take the new condition for its
/// own. `None` when it cannot be read to its end.
pub fn and_condition(
    engine: Engine,
    filter: &str,
    column: &Column,
    comparison: Comparison,
    value: &str,
) -> Option<String> {
    let closed = closed(filter);
    let code = read(engine, &closed)?;
    let condition = condition(engine, column, comparison, value);
    let Some(last) = code.len().checked_sub(2) else {
        return Some(condition);
    };
    let typed = code.slice(0, last);
    let typed = match has_or(engine, &code) {
        true => format!("({typed})"),
        false => typed.to_owned(),
    };
    // A comment may follow, and would hide what comes after it.
    let (before, after) = (code.span(0).start, code.span(last).end);
    Some(format!(
        "{}{typed} and {condition}{}",
        &filter[..before],
        &filter[after..]
    ))
}

/// Whether the text a cell of the result type `shown_type` shows is one the server reads
/// back as the value it holds.
pub fn reads_back(engine: Engine, shown_type: &str, text: &str) -> bool {
    // Bytes that are not text in the column's encoding were replaced to show them.
    if text.contains(char::REPLACEMENT_CHARACTER) {
        return false;
    }
    if engine != Engine::Postgres {
        return true;
    }
    // `infinity` and years before 1 have no text the server reads back.
    let is_time = matches!(shown_type, "date" | "time" | "timestamp" | "timestamptz");
    // The driver names the values it has no text for.
    !(is_time && text.starts_with(['<', '-'])
        || text.starts_with(&format!("<{shown_type} value, ")))
}

fn condition(engine: Engine, column: &Column, comparison: Comparison, value: &str) -> String {
    let name = quote_for(engine)(&column.name);
    let operator = match comparison {
        Comparison::Equal => "=",
        Comparison::NotEqual => "<>",
        Comparison::Greater => ">",
        Comparison::Less => "<",
        Comparison::IsNull => return format!("{name} is null"),
        Comparison::IsNotNull => return format!("{name} is not null"),
    };
    let value = typed_literal(engine, value, &column.type_name);
    format!("{name} {operator} {value}")
}

/// Whether an operator outside parentheses binds less tightly than `and`.
fn has_or(engine: Engine, code: &Code<'_>) -> bool {
    let mut at = 0;
    while at < code.len() {
        if code.kind(at) == Some(TokenKind::OpenParen) {
            at = code.closing(at);
        }
        // To MySQL, `||` is an `or` too, and `:=` comes after all others.
        let symbol = engine.speaks_mysql() && (code.is_symbol(at, "|") || code.is_symbol(at, ":"));
        if symbol || code.is_any(at, &["or", "xor"]) {
            return true;
        }
        at += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use Comparison::{Equal, Greater, IsNotNull, IsNull, Less, NotEqual};

    fn column(name: &str, type_name: &str) -> Column {
        Column {
            name: name.into(),
            type_name: type_name.into(),
        }
    }

    #[test]
    fn a_condition_is_written_by_the_type_and_the_engine() {
        let cases = [
            (Engine::Postgres, "id", "int8", Equal, "7", "id = 7"),
            (
                Engine::Postgres,
                "id",
                "numeric",
                Less,
                "-1.50",
                "id < -1.50",
            ),
            (
                Engine::Postgres,
                "id",
                "numeric",
                Equal,
                "NaN",
                "id = 'NaN'",
            ),
            (
                Engine::Postgres,
                "id",
                "int4",
                Equal,
                "1 or true",
                "id = '1 or true'",
            ),
            (
                Engine::Postgres,
                "Full Name",
                "text",
                Equal,
                "O'Brien",
                "\"Full Name\" = 'O''Brien'",
            ),
            (
                Engine::Postgres,
                "at",
                "date",
                Greater,
                "2025-01-02",
                "at > '2025-01-02'",
            ),
            (
                Engine::MySql,
                "name",
                "varchar",
                NotEqual,
                "a\\'b",
                "`name` <> 'a\\\\''b'",
            ),
            (
                Engine::MySql,
                "id",
                "bigint unsigned",
                Greater,
                "7",
                "`id` > 7",
            ),
            (
                Engine::SqlServer,
                "name",
                "nvarchar",
                Equal,
                "ñ'",
                "[name] = N'ñ'''",
            ),
            (
                Engine::SqlServer,
                "at",
                "datetime2",
                Less,
                "2025-01-02",
                "[at] < N'2025-01-02'",
            ),
            (
                Engine::Sqlite,
                "index",
                "INTEGER",
                Equal,
                "7",
                "\"index\" = 7",
            ),
            (Engine::Sqlite, "name", "TEXT", IsNull, "", "name is null"),
            (
                Engine::SqlServer,
                "name",
                "xml",
                IsNotNull,
                "",
                "[name] is not null",
            ),
        ];
        for (engine, name, type_name, comparison, value, expected) in cases {
            let column = column(name, type_name);
            let filter = and_condition(engine, " ", &column, comparison, value);
            assert_eq!(filter.as_deref(), Some(expected));
        }
    }

    #[test]
    fn what_was_typed_stays_and_keeps_its_meaning() {
        let cases = [
            (Engine::Postgres, "a = 1", "a = 1 and id = 7"),
            (
                Engine::Postgres,
                "a = 1 OR b = 2",
                "(a = 1 OR b = 2) and id = 7",
            ),
            (
                Engine::Postgres,
                "(a = 1 or b = 2)",
                "(a = 1 or b = 2) and id = 7",
            ),
            (
                Engine::Postgres,
                "a = 'x or y' ",
                "a = 'x or y' and id = 7 ",
            ),
            (Engine::Postgres, "a || 'x' = b", "a || 'x' = b and id = 7"),
            (Engine::MySql, "a || b", "(a || b) and `id` = 7"),
            (Engine::MySql, "a xor b", "(a xor b) and `id` = 7"),
            (Engine::Postgres, "a = 1 -- or", "a = 1 and id = 7 -- or"),
        ];
        for (engine, filter, expected) in cases {
            let added = and_condition(engine, filter, &column("id", "int"), Equal, "7");
            assert_eq!(added.as_deref(), Some(expected));
        }
    }

    #[test]
    fn nothing_is_added_to_a_text_left_open() {
        for filter in [
            "a = 'x",
            "(a = 1",
            "a = 1) or (b = 2",
            "a = 1; select 1",
            "\"a",
        ] {
            let added = and_condition(Engine::Postgres, filter, &column("id", "int4"), Equal, "7");
            assert_eq!(added, None, "{filter}");
        }
        let mongo = and_condition(Engine::MongoDb, "", &column("id", "int"), Equal, "7");
        assert_eq!(mongo, None);
    }

    #[test]
    fn placeholders_of_a_value_do_not_read_back() {
        for (shown_type, text, expected) in [
            ("interval", "<interval value, 16 bytes>", false),
            ("date", "-000043-03-15", false),
            ("int4", "-43", true),
            ("text", "<b>", true),
            ("text", "a\u{FFFD}", false),
        ] {
            let read = reads_back(Engine::Postgres, shown_type, text);
            assert_eq!(read, expected, "{text}");
        }
        assert!(reads_back(Engine::MySql, "time", "-10:00:00"));
    }
}

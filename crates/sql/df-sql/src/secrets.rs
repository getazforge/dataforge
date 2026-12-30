//! Hides the passwords a statement is written with, for what keeps its text.

use std::borrow::Cow;

use crate::Dialect;
use crate::lexer::{TokenKind, tokenize_as};

/// One of them in a statement says that its strings may be secrets.
const MARKS: [&str; 6] = [
    "password",
    "passwd",
    "pwd",
    "identified",
    "secret",
    "credential",
];

const HIDDEN: &str = "'***'";

/// `sql`, with every string hidden if it is about passwords: which of them is one takes
/// the grammar of each engine to tell. A `$$` body about passwords is hidden the same way.
pub fn mask_secrets(dialect: Dialect, sql: &str) -> Cow<'_, str> {
    if !is_marked(sql) {
        return sql.into();
    }
    let mut masked = String::with_capacity(sql.len());
    for token in tokenize_as(dialect, sql) {
        let text = token.text(sql);
        // MySQL reads double quotes as a string too.
        let is_string =
            token.kind == TokenKind::String || (dialect == Dialect::MySql && text.starts_with('"'));
        match dollar_quoted(text) {
            Some((quote, body, end)) if is_string && is_marked(body) => {
                masked.push_str(quote);
                masked.push_str(&mask_secrets(dialect, body));
                masked.push_str(end);
            }
            _ if is_string => masked.push_str(HIDDEN),
            _ => masked.push_str(text),
        }
    }
    masked.into()
}

fn is_marked(sql: &str) -> bool {
    let sql = sql.to_ascii_lowercase();
    MARKS.iter().any(|mark| sql.contains(mark))
}

/// The opening quote, the body and the closing quote of `$tag$..$tag$`; the last is empty
/// when it is missing.
fn dollar_quoted(text: &str) -> Option<(&str, &str, &str)> {
    let tag = text.strip_prefix('$')?.find('$')?;
    let (quote, rest) = text.split_at(tag + 2);
    Some(match rest.strip_suffix(quote) {
        Some(body) => (quote, body, quote),
        None => (quote, rest, ""),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::{MySql, Postgres, SqlServer};

    #[test]
    fn the_strings_of_a_statement_about_passwords_are_hidden() {
        for (dialect, sql, masked) in [
            (
                Postgres,
                "alter role ann PASSWORD 'hunter2' valid until '2027-01-01'",
                "alter role ann PASSWORD '***' valid until '***'",
            ),
            (
                Postgres,
                r"create user ann password E'hun\'ter2'",
                "create user ann password '***'",
            ),
            (
                Postgres,
                "do $a$ begin alter role ann password 'hunter2'; end $a$",
                "do $a$ begin alter role ann password '***'; end $a$",
            ),
            (
                Postgres,
                "select dblink('host=b password=hunter2')",
                "select dblink('***')",
            ),
            (
                MySql,
                "create user ann identified by \"hunter2\"",
                "create user ann identified by '***'",
            ),
            (
                SqlServer,
                "create login ann with password = N'hunter2'",
                "create login ann with password = N'***'",
            ),
            (Postgres, "password 'open", "password '***'"),
            (Postgres, "password $$hunter2$$", "password '***'"),
            (Postgres, "do $$password 'open", "do $$password '***'"),
        ] {
            assert_eq!(mask_secrets(dialect, sql), masked);
        }
    }

    #[test]
    fn any_other_statement_is_kept_as_written() {
        for sql in [
            "select 'hunter2', \"a\" from t -- c",
            "select password from users",
            "create function f() returns int as $$ select 1 $$ language sql",
        ] {
            assert_eq!(mask_secrets(Postgres, sql), sql);
        }
    }
}

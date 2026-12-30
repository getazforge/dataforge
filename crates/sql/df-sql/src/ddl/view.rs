//! View and materialized view statements.

use super::object::{comment_statement, drop_statement, rename_statement};
use crate::Dialect;
use crate::lexer::{TokenKind, tokenize_as};
use crate::quote::{ident, qualified};

pub fn drop_view(schema: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    drop_statement("view", &qualified(schema, name), if_exists, cascade)
}

pub fn drop_materialized_view(schema: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    let name = qualified(schema, name);
    drop_statement("materialized view", &name, if_exists, cascade)
}

/// The view stays in its schema: `new_name` is a bare name.
pub fn rename_view(schema: &str, name: &str, new_name: &str) -> String {
    rename_statement("view", &qualified(schema, name), &ident(new_name))
}

/// The view stays in its schema: `new_name` is a bare name.
pub fn rename_materialized_view(schema: &str, name: &str, new_name: &str) -> String {
    let name = qualified(schema, name);
    rename_statement("materialized view", &name, &ident(new_name))
}

/// `source` is SQL the user writes and passes through unchanged; `options` are the view's
/// `name=value` settings.
pub fn create_view(schema: &str, name: &str, options: &[String], source: &str) -> String {
    view_statement("create view", schema, name, options, source)
}

/// Created empty: reading the source's rows is left to a `refresh`.
pub fn create_materialized_view(
    schema: &str,
    name: &str,
    options: &[String],
    source: &str,
) -> String {
    let head = "create materialized view";
    let mut statement = view_statement(head, schema, name, options, source);
    push_clause(&mut statement, "with no data");
    statement
}

/// Replaces the view's query. The server resets the options the statement does not repeat.
pub fn replace_view(schema: &str, name: &str, options: &[String], source: &str) -> String {
    view_statement("create or replace view", schema, name, options, source)
}

fn view_statement(
    head: &str,
    schema: &str,
    name: &str,
    options: &[String],
    source: &str,
) -> String {
    let with = if options.is_empty() {
        String::new()
    } else {
        format!(" with ({})", options.join(", "))
    };
    format!(
        "{head} {}{with} as\n{}",
        qualified(schema, name),
        view_query(Dialect::Postgres, source)
    )
}

/// A view's query, ready for what its statement adds after it: without its terminator, even
/// one before trailing comments, and with a line break when it ends in a line comment, which
/// would swallow the addition.
pub(super) fn view_query(dialect: Dialect, source: &str) -> String {
    let source = source.trim();
    let tokens = tokenize_as(dialect, source);
    let end = tokens
        .iter()
        .rposition(|token| !token.kind.is_trivia() && token.kind != TokenKind::Semicolon)
        .map_or(0, |last| last + 1);
    let (body, tail) = tokens.split_at(end);
    let unterminated = tail
        .iter()
        .filter(|token| token.kind != TokenKind::Semicolon);
    let mut query: String = body
        .iter()
        .chain(unterminated)
        .map(|token| token.text(source))
        .collect();
    query.truncate(query.trim_end().len());
    let ends_in_line_comment = tail
        .iter()
        .rfind(|token| token.kind == TokenKind::Comment)
        .is_some_and(|comment| !comment.text(source).starts_with("/*"));
    if ends_in_line_comment {
        query.push('\n');
    }
    query
}

/// Adds `clause` on the line after a [`view_query`], which may have broken it already.
pub(super) fn push_clause(statement: &mut String, clause: &str) {
    if !statement.ends_with('\n') {
        statement.push('\n');
    }
    statement.push_str(clause);
}

/// An empty comment removes it.
pub fn comment_on_view(schema: &str, name: &str, comment: &str) -> String {
    comment_statement("view", &qualified(schema, name), comment)
}

/// An empty comment removes it.
pub fn comment_on_materialized_view(schema: &str, name: &str, comment: &str) -> String {
    comment_statement("materialized view", &qualified(schema, name), comment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_both_kinds_of_view() {
        let options = ["fillfactor=70".to_owned()];
        let cases = [
            (
                create_view("s", "v", &[], " SELECT 1;"),
                "create view s.v as\nSELECT 1",
            ),
            (
                create_view("Sales", "a\"b", &options, "select 1\n"),
                "create view \"Sales\".\"a\"\"b\" with (fillfactor=70) as\nselect 1",
            ),
            (
                create_materialized_view("s", "order", &[], "select 1;\n"),
                "create materialized view s.\"order\" as\nselect 1\nwith no data",
            ),
            (
                create_materialized_view("s", "v", &options, " SELECT a\n   FROM t;"),
                "create materialized view s.v with (fillfactor=70) as\nSELECT a\n   FROM t\n\
                 with no data",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn replaces_a_view_keeping_its_options() {
        let cases = [
            (
                ("s", "v", &[][..], "select 1"),
                "create or replace view s.v as\nselect 1",
            ),
            (
                (
                    "s",
                    "Totals",
                    &["security_invoker=true", "check_option=local"][..],
                    "  select a from t;\n",
                ),
                "create or replace view s.\"Totals\" with (security_invoker=true, \
                 check_option=local) as\nselect a from t",
            ),
        ];
        for ((schema, name, options, source), expected) in cases {
            let options: Vec<String> = options.iter().map(|o| (*o).to_owned()).collect();
            assert_eq!(replace_view(schema, name, &options, source), expected);
        }
    }

    #[test]
    fn a_line_comment_that_ends_a_view_ends_its_line() {
        let source = "select 1 -- note";
        let cases = [
            (
                create_view("s", "v", &[], source),
                "create view s.v as\nselect 1 -- note\n",
            ),
            (
                replace_view("s", "v", &[], source),
                "create or replace view s.v as\nselect 1 -- note\n",
            ),
            (
                create_materialized_view("s", "v", &[], source),
                "create materialized view s.v as\nselect 1 -- note\nwith no data",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn a_query_loses_the_terminator_before_its_trailing_comments() {
        let cases = [
            ("select 1; -- note", "select 1 -- note\n"),
            ("select 1; -- a;\n-- b\n", "select 1 -- a;\n-- b\n"),
            ("select 1; /* a; */", "select 1 /* a; */"),
            ("select 1; -- a\n/* b */;", "select 1 -- a\n/* b */"),
            ("select 1 -- a\n;", "select 1 -- a\n"),
            ("select ';' -- a", "select ';' -- a\n"),
            ("select 1; select 2; -- a", "select 1; select 2 -- a\n"),
        ];
        for dialect in Dialect::ALL {
            for (source, expected) in cases {
                assert_eq!(view_query(dialect, source), expected, "{dialect}");
            }
        }
    }

    #[test]
    fn drops_and_renames_both_kinds_of_view() {
        let cases = [
            (drop_view("s", "v", false, false), "drop view s.v"),
            (
                drop_view("Sales", "a\"b", true, true),
                "drop view if exists \"Sales\".\"a\"\"b\" cascade",
            ),
            (
                drop_materialized_view("s", "v", false, false),
                "drop materialized view s.v",
            ),
            (
                drop_materialized_view("s", "order", true, true),
                "drop materialized view if exists s.\"order\" cascade",
            ),
            (
                rename_view("s", "My View", "order"),
                "alter view s.\"My View\" rename to \"order\"",
            ),
            (
                rename_materialized_view("s", "v", "Totals"),
                "alter materialized view s.v rename to \"Totals\"",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn comments_on_both_kinds_of_view() {
        let cases = [
            (
                comment_on_view("s", "v", "the user's"),
                "comment on view s.v is 'the user''s'",
            ),
            (comment_on_view("s", "v", ""), "comment on view s.v is null"),
            (
                comment_on_materialized_view("s", "My View", "totals"),
                "comment on materialized view s.\"My View\" is 'totals'",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

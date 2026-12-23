//! View and materialized view statements.

use super::object::{drop_statement, rename_statement};
use super::routine::without_terminator;
use crate::quote::{ident, literal, qualified};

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

/// Replaces the view's query. `source` is SQL the user writes and passes through
/// unchanged; `options` are the view's `name=value` settings, which the server resets
/// unless the statement repeats them.
pub fn replace_view(schema: &str, name: &str, options: &[String], source: &str) -> String {
    let with = if options.is_empty() {
        String::new()
    } else {
        format!(" with ({})", options.join(", "))
    };
    format!(
        "create or replace view {}{with} as\n{}",
        qualified(schema, name),
        without_terminator(source)
    )
}

/// An empty comment removes it.
pub fn comment_on_view(schema: &str, name: &str, comment: &str) -> String {
    let comment = if comment.is_empty() {
        "null".to_owned()
    } else {
        literal(comment)
    };
    format!("comment on view {} is {comment}", qualified(schema, name))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn comments_on_a_view() {
        let cases = [
            ("the user's", "comment on view s.v is 'the user''s'"),
            ("", "comment on view s.v is null"),
        ];
        for (comment, expected) in cases {
            assert_eq!(comment_on_view("s", "v", comment), expected);
        }
    }
}

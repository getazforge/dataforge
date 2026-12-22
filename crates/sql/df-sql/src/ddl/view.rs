//! View statements.

use super::routine::without_terminator;
use crate::quote::{literal, qualified};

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

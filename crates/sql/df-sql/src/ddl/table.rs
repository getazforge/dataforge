//! Statements about a table: dropping, emptying, renaming and its comments.

use super::object::{comment_statement, drop_statement, rename_statement};
use crate::quote::{ident, qualified};

pub fn drop_table(schema: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    drop_statement("table", &qualified(schema, name), if_exists, cascade)
}

pub fn truncate_table(schema: &str, name: &str, restart_identity: bool) -> String {
    let restart = if restart_identity {
        " restart identity"
    } else {
        ""
    };
    format!("truncate table {}{restart}", qualified(schema, name))
}

/// The table stays in its schema: `new_name` is a bare name.
pub fn rename_table(schema: &str, name: &str, new_name: &str) -> String {
    rename_statement("table", &qualified(schema, name), &ident(new_name))
}

/// An empty comment removes it.
pub fn comment_on_table(schema: &str, name: &str, comment: &str) -> String {
    comment_statement("table", &qualified(schema, name), comment)
}

/// An empty comment removes it.
pub fn comment_on_column(schema: &str, table: &str, column: &str, comment: &str) -> String {
    let name = format!("{}.{}", qualified(schema, table), ident(column));
    comment_statement("column", &name, comment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_appear_only_when_asked_for() {
        assert_eq!(drop_table("s", "t", false, false), "drop table s.t");
        assert_eq!(
            drop_table("s", "t", true, true),
            "drop table if exists s.t cascade"
        );
        assert_eq!(truncate_table("s", "t", false), "truncate table s.t");
        assert_eq!(
            truncate_table("s", "t", true),
            "truncate table s.t restart identity"
        );
    }

    #[test]
    fn names_that_need_quotes_get_them() {
        assert_eq!(
            rename_table("Sales", "order", "a\"b"),
            "alter table \"Sales\".\"order\" rename to \"a\"\"b\""
        );
    }

    #[test]
    fn comments_on_a_table_and_its_columns() {
        let cases = [
            (
                comment_on_table("s", "t", "the user's"),
                "comment on table s.t is 'the user''s'",
            ),
            (
                comment_on_table("Sales", "a\"b", ""),
                "comment on table \"Sales\".\"a\"\"b\" is null",
            ),
            (
                comment_on_column("s", "t", "c", "two\n'lines'"),
                "comment on column s.t.c is 'two\n''lines'''",
            ),
            (
                comment_on_column("Sales", "order", "a.\"b", ""),
                "comment on column \"Sales\".\"order\".\"a.\"\"b\" is null",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

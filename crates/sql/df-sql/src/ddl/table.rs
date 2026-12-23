//! Statements that change a table as a whole.

use crate::quote::{ident, qualified};

pub fn drop_table(schema: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    let cascade = if cascade { " cascade" } else { "" };
    let drop = drop_statement(&qualified(schema, name), if_exists);
    format!("{drop}{cascade}")
}

/// `table` is already quoted.
pub(super) fn drop_statement(table: &str, if_exists: bool) -> String {
    let if_exists = if if_exists { "if exists " } else { "" };
    format!("drop table {if_exists}{table}")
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
    rename_statement(&qualified(schema, name), &ident(new_name))
}

/// `table` and `new_name` are already quoted.
pub(super) fn rename_statement(table: &str, new_name: &str) -> String {
    format!("alter table {table} rename to {new_name}")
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
}

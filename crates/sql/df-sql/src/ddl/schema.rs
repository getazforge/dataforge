//! Schema statements.

use super::object::{drop_statement, rename_statement};
use crate::quote::ident;

pub fn drop_schema(name: &str, if_exists: bool, cascade: bool) -> String {
    drop_statement("schema", &ident(name), if_exists, cascade)
}

pub fn rename_schema(name: &str, new_name: &str) -> String {
    rename_statement("schema", &ident(name), &ident(new_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_and_renames_a_schema() {
        let cases = [
            (drop_schema("s", false, false), "drop schema s"),
            (
                drop_schema("My Schema", true, true),
                "drop schema if exists \"My Schema\" cascade",
            ),
            (
                rename_schema("s", "a\"b"),
                "alter schema s rename to \"a\"\"b\"",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

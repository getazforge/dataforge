//! Index statements. `elements` is the SQL after the table or access method: the column
//! list and any clause that follows it.

use crate::quote::{ident, literal, qualified};

/// The index goes to the table's schema, so its name is bare. Without `method` the
/// server uses `btree`.
pub fn create_index(
    schema: &str,
    table: &str,
    name: &str,
    unique: bool,
    method: Option<&str>,
    elements: &str,
) -> String {
    let unique = if unique { "unique " } else { "" };
    let method = method
        .map(|method| format!("using {} ", ident(method)))
        .unwrap_or_default();
    format!(
        "create {unique}index {} on {} {method}{elements}",
        ident(name),
        qualified(schema, table)
    )
}

pub fn drop_index(schema: &str, name: &str) -> String {
    format!("drop index {}", qualified(schema, name))
}

pub fn comment_on_index(schema: &str, name: &str, comment: &str) -> String {
    format!(
        "comment on index {} is {}",
        qualified(schema, name),
        literal(comment)
    )
}

pub fn set_index_tablespace(schema: &str, name: &str, tablespace: &str) -> String {
    format!(
        "alter index {} set tablespace {}",
        qualified(schema, name),
        ident(tablespace)
    )
}

pub fn cluster_on_index(schema: &str, table: &str, index: &str) -> String {
    format!(
        "alter table {} cluster on {}",
        qualified(schema, table),
        ident(index)
    )
}

pub fn replica_identity_using_index(schema: &str, table: &str, index: &str) -> String {
    format!(
        "alter table {} replica identity using index {}",
        qualified(schema, table),
        ident(index)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_an_index() {
        let cases = [
            (
                ("s", "t", "i", false, None, "(a)"),
                "create index i on s.t (a)",
            ),
            (
                ("s", "t", "i", true, None, "(a) where (a > 0)"),
                "create unique index i on s.t (a) where (a > 0)",
            ),
            (
                ("Sales", "order", "By Name", false, Some("gin"), "(tags)"),
                "create index \"By Name\" on \"Sales\".\"order\" using gin (tags)",
            ),
        ];
        for ((schema, table, name, unique, method, elements), expected) in cases {
            assert_eq!(
                create_index(schema, table, name, unique, method, elements),
                expected
            );
        }
    }

    #[test]
    fn changes_an_existing_index() {
        let cases = [
            (drop_index("s", "User"), "drop index s.\"User\""),
            (
                comment_on_index("s", "i", "it's used"),
                "comment on index s.i is 'it''s used'",
            ),
            (
                set_index_tablespace("s", "i", "Fast"),
                "alter index s.i set tablespace \"Fast\"",
            ),
            (
                cluster_on_index("s", "t", "i"),
                "alter table s.t cluster on i",
            ),
            (
                replica_identity_using_index("s", "t", "i"),
                "alter table s.t replica identity using index i",
            ),
        ];
        for (actual, expected) in cases {
            assert_eq!(actual, expected);
        }
    }
}

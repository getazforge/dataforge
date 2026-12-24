//! The statement that creates a view.

use super::quote;
use crate::ddl::without_terminator;
use crate::quote::qualified_with;

/// The clauses of a view besides its query, in the server's words. One left out takes the
/// server's default.
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewClauses<'a> {
    /// `UNDEFINED`, `MERGE` or `TEMPTABLE`.
    pub algorithm: Option<&'a str>,
    /// `DEFINER` or `INVOKER`.
    pub sql_security: Option<&'a str>,
    /// The view's column names, quoted and in parentheses, when the query does not give
    /// them.
    pub column_list: Option<&'a str>,
    /// `CASCADED` or `LOCAL`.
    pub check_option: Option<&'a str>,
}

/// `source` and the clauses pass through unchanged. The definer is whoever runs the
/// statement.
pub fn create_view(schema: &str, name: &str, clauses: ViewClauses, source: &str) -> String {
    let mut statement = "create".to_owned();
    if let Some(algorithm) = clauses.algorithm {
        statement += &format!(" algorithm = {}", algorithm.to_ascii_lowercase());
    }
    if let Some(security) = clauses.sql_security {
        statement += &format!(" sql security {}", security.to_ascii_lowercase());
    }
    statement += &format!(" view {}", qualified_with(quote, schema, name));
    if let Some(columns) = clauses.column_list {
        statement += &format!(" {columns}");
    }
    statement += &format!(" as\n{}", without_terminator(source));
    if let Some(check) = clauses.check_option {
        let check = check.to_ascii_lowercase();
        statement += &format!("\nwith {check} check option");
    }
    statement
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_view() {
        let every = ViewClauses {
            algorithm: Some("MERGE"),
            sql_security: Some("INVOKER"),
            column_list: Some("(`k`,`l`)"),
            check_option: Some("LOCAL"),
        };
        let cases = [
            (
                create_view("s", "v", ViewClauses::default(), "select 1"),
                "create view `s`.`v` as\nselect 1",
            ),
            (
                create_view("Sales", "a`b", every, "select 1,2"),
                "create algorithm = merge sql security invoker view `Sales`.`a``b` (`k`,`l`) as\n\
                 select 1,2\nwith local check option",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

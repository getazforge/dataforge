//! The statement that creates a view.

use super::qualified;
use crate::Dialect;
use crate::ddl::sqlite::view_query;

/// The clauses of a view besides its query.
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewClauses<'a> {
    /// The view's column names, quoted and in parentheses.
    pub column_list: Option<&'a str>,
    pub schemabinding: bool,
    pub view_metadata: bool,
    pub check_option: bool,
}

/// `source` and the column list pass through unchanged.
pub fn create_view(schema: &str, name: &str, clauses: ViewClauses, source: &str) -> String {
    let mut statement = format!("create view {}", qualified(schema, name));
    if let Some(columns) = clauses.column_list {
        statement += &format!(" {columns}");
    }
    let attributes: Vec<&str> = [
        (clauses.schemabinding, "schemabinding"),
        (clauses.view_metadata, "view_metadata"),
    ]
    .into_iter()
    .filter_map(|(set, attribute)| set.then_some(attribute))
    .collect();
    if !attributes.is_empty() {
        statement += &format!(" with {}", attributes.join(", "));
    }
    statement += &format!(" as\n{}", view_query(Dialect::SqlServer, source));
    if clauses.check_option {
        if !statement.ends_with('\n') {
            statement.push('\n');
        }
        statement += "with check option";
    }
    statement
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_view() {
        let every = ViewClauses {
            column_list: Some("([k], [l])"),
            schemabinding: true,
            view_metadata: true,
            check_option: true,
        };
        let one = ViewClauses {
            view_metadata: true,
            ..ViewClauses::default()
        };
        let checked = ViewClauses {
            check_option: true,
            ..ViewClauses::default()
        };
        let cases = [
            (
                create_view("dbo", "a]b", ViewClauses::default(), "select 1 as x;"),
                "create view [dbo].[a]]b] as\nselect 1 as x",
            ),
            (
                create_view("dbo", "v", one, "select 1 as x"),
                "create view [dbo].[v] with view_metadata as\nselect 1 as x",
            ),
            (
                create_view("dbo", "v", every, "select a, b from dbo.t"),
                "create view [dbo].[v] ([k], [l]) with schemabinding, view_metadata as\n\
                 select a, b from dbo.t\nwith check option",
            ),
            (
                create_view("dbo", "v", ViewClauses::default(), "select 1 as x -- a;"),
                "create view [dbo].[v] as\nselect 1 as x -- a;\n",
            ),
            (
                create_view("dbo", "v", checked, "select a from dbo.t -- a\n"),
                "create view [dbo].[v] as\nselect a from dbo.t -- a\nwith check option",
            ),
            (
                create_view("dbo", "v", checked, "select a from dbo.t /* -- a */;"),
                "create view [dbo].[v] as\nselect a from dbo.t /* -- a */\nwith check option",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

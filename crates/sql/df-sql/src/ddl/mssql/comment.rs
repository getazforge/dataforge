//! SQL Server has no `comment on`: a comment is the extended property `MS_Description`,
//! which its own tools show and edit.

use crate::quote::mssql_literal;

/// Comments the table, or its column `column`. Each must have no comment yet.
pub fn add_comment(schema: &str, table: &str, column: Option<&str>, comment: &str) -> String {
    let mut statement = format!(
        "exec sys.sp_addextendedproperty N'MS_Description', {}, N'SCHEMA', {}, N'TABLE', {}",
        mssql_literal(comment),
        mssql_literal(schema),
        mssql_literal(table)
    );
    if let Some(column) = column {
        statement += &format!(", N'COLUMN', {}", mssql_literal(column));
    }
    statement
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_a_table_or_one_of_its_columns() {
        let table = "exec sys.sp_addextendedproperty N'MS_Description', N'the user''s', \
                     N'SCHEMA', N'dbo', N'TABLE', N't'";
        assert_eq!(add_comment("dbo", "t", None, "the user's"), table);
        assert_eq!(
            add_comment("dbo", "t", Some("a]b"), "the user's"),
            format!("{table}, N'COLUMN', N'a]b'")
        );
    }
}

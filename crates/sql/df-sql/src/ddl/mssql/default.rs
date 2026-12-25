//! SQL Server neither drops nor retypes a column while a default constraint is on it.
//! The constraint's name is mostly one the server made up, so the batch that changes the
//! column looks it up there.

use super::{alter_table, quote};
use crate::quote::{mssql_continued, mssql_literal};

/// `change` to the column `name`, run with the column's default constraint out of the
/// way, if it has one. With `restore`, the expression of that default, the constraint is
/// added back under the name it had.
///
/// One batch, but not atomic by itself: the caller runs it in a transaction, so that a
/// failing `change` does not leave the column without its default.
pub(super) fn without_default(
    schema: &str,
    table: &str,
    name: &str,
    change: &str,
    restore: Option<&str>,
) -> String {
    let target = alter_table(schema, table);
    let object = mssql_literal(&super::qualified(schema, table));
    let column = mssql_literal(name);
    let drop = mssql_literal(&format!("{target} drop constraint "));
    let mut batch = format!(
        "declare @default sysname, @sql nvarchar(max)\n\
         select @default = name from sys.default_constraints\n  \
           where parent_object_id = object_id({object})\n  \
           and parent_column_id = columnproperty(parent_object_id, {column}, 'ColumnId')\n\
         set @sql = {drop} + quotename(@default)\n\
         if @default is not null exec (@sql)\n\
         {change}"
    );
    if let Some(expression) = restore {
        let add = mssql_literal(&format!("{target} add constraint "));
        // The catalog writes the expression's literals raw, and `@sql` is read as T-SQL:
        // they are escaped for that reading, then with the rest for the batch's.
        let expression = mssql_continued(expression);
        let rest = mssql_literal(&format!(" default {expression} for {}", quote(name)));
        // `nvarchar(max)` first: a long expression would be cut at 4000 characters.
        batch.push_str(&format!(
            "\nset @sql = convert(nvarchar(max), {add}) + quotename(@default) + {rest}\n\
             if @default is not null exec (@sql)"
        ));
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_the_constraint_it_finds_before_the_change() {
        assert_eq!(
            without_default("s'1", "t", "a]b'c", "change", None),
            "declare @default sysname, @sql nvarchar(max)\n\
             select @default = name from sys.default_constraints\n  \
               where parent_object_id = object_id(N'[s''1].[t]')\n  \
               and parent_column_id = columnproperty(parent_object_id, N'a]b''c', 'ColumnId')\n\
             set @sql = N'alter table [s''1].[t] drop constraint ' + quotename(@default)\n\
             if @default is not null exec (@sql)\n\
             change"
        );
    }

    #[test]
    fn adds_the_default_back_under_its_name() {
        let batch = without_default("dbo", "t", "a]b", "change", Some("('x')"));

        let after = batch
            .split_once("\nchange\n")
            .expect("changes the column")
            .1;
        assert_eq!(
            after,
            "set @sql = convert(nvarchar(max), N'alter table [dbo].[t] add constraint ') \
             + quotename(@default) + N' default (''x'') for [a]]b]'\n\
             if @default is not null exec (@sql)"
        );
    }

    #[test]
    fn keeps_a_backslash_before_a_line_break_through_both_readings() {
        for line_break in ["\n", "\r\n"] {
            let name = format!("a\\{line_break}'b");
            let expression = format!("('c\\{line_break}''d')");

            let batch = without_default("dbo", "t", &name, "change", Some(&expression));

            let (two, three) = (line_break.repeat(2), line_break.repeat(3));
            // Read once, as the batch is.
            assert!(batch.contains(&format!(
                "columnproperty(parent_object_id, N'a\\\\{two}''b', 'ColumnId')"
            )));
            // The expression is read twice, the name in brackets only once.
            assert!(batch.contains(&format!(
                "N' default (''c\\\\\\{three}''''d'') for [a\\\\{two}''b]'"
            )));
        }
    }
}

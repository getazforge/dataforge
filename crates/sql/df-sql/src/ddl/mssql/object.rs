//! Dropping tables, views, routines and schemas, truncating tables and renaming.

use super::{qualified, quote};
use crate::ddl::RoutineKind;
use crate::ddl::object::drop_statement;
use crate::quote::mssql_literal;

pub fn drop_table(schema: &str, name: &str, if_exists: bool) -> String {
    drop_statement("table", &qualified(schema, name), if_exists, false)
}

pub fn drop_view(schema: &str, name: &str, if_exists: bool) -> String {
    drop_statement("view", &qualified(schema, name), if_exists, false)
}

/// SQL Server has no overloads, so the name alone picks the routine.
pub fn drop_routine(kind: RoutineKind, schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified(schema, name);
    drop_statement(kind.keyword(), &name, if_exists, false)
}

/// The server drops a schema only once it is empty.
pub fn drop_schema(name: &str, if_exists: bool) -> String {
    drop_statement("schema", &quote(name), if_exists, false)
}

/// Always reseeds the table's identity.
pub fn truncate_table(schema: &str, name: &str) -> String {
    format!("truncate table {}", qualified(schema, name))
}

/// Renames a table or a view, which stays in its schema. `sp_rename` takes both names as
/// strings: the full one in brackets and the new one bare. Without the type, the server
/// could also read `[a].[b]` as column `b` of a table `a`, and refuse it as ambiguous.
pub fn rename_object(schema: &str, name: &str, new_name: &str) -> String {
    format!(
        "exec sp_rename {}, {}, 'OBJECT'",
        mssql_literal(&qualified(schema, name)),
        mssql_literal(new_name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_every_name_in_brackets() {
        let cases = [
            (
                drop_table("dbo", "order", false),
                "drop table [dbo].[order]",
            ),
            (
                drop_table("dbo", "a]; b", true),
                "drop table if exists [dbo].[a]]; b]",
            ),
            (
                drop_routine(RoutineKind::Function, "dbo", "f", false),
                "drop function [dbo].[f]",
            ),
            (
                drop_routine(RoutineKind::Procedure, "dbo", "a]b", true),
                "drop procedure if exists [dbo].[a]]b]",
            ),
            (drop_view("s", "v", false), "drop view [s].[v]"),
            (drop_view("s", "v", true), "drop view if exists [s].[v]"),
            (drop_schema("My.Schema", false), "drop schema [My.Schema]"),
            (drop_schema("s", true), "drop schema if exists [s]"),
            (truncate_table("dbo", "t"), "truncate table [dbo].[t]"),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn renames_with_the_old_name_quoted_and_the_new_one_bare() {
        assert_eq!(
            rename_object("s'1", "a]b.c'd", "e]f.g'h"),
            "exec sp_rename N'[s''1].[a]]b.c''d]', N'e]f.g''h', 'OBJECT'"
        );
    }
}

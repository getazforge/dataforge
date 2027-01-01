//! A SQL Server column as `create table` and `alter table` write it, and the changes to
//! an existing table.

use super::default::without_default;
use super::{alter_table, qualified, quote};
use crate::ddl::{Column, Identity};
use crate::quote::mssql_literal;

/// `sp_rename` takes both names as strings: the column's full name, in brackets, and the
/// new one bare.
pub fn rename_column(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    let path = format!("{}.{}", qualified(schema, table), quote(name));
    format!(
        "exec sp_rename {}, {}, 'COLUMN'",
        mssql_literal(&path),
        mssql_literal(new_name)
    )
}

pub fn add_column(schema: &str, table: &str, column: &Column) -> String {
    format!(
        "{} add {} {}",
        alter_table(schema, table),
        quote(&column.name),
        with_nullability(&column.data_type, column.not_null)
    )
}

/// What follows the type of an identity column, which must be `not null`. The two numbers
/// go together or not at all.
pub fn identity_clause(identity: &Identity) -> String {
    let number = |value: &str| match value {
        "" => "1".to_owned(),
        value => value.to_owned(),
    };
    format!(
        "identity({}, {})",
        number(&identity.start),
        number(&identity.step)
    )
}

/// `alter column` defines the column anew: left out, its nullability becomes `null` and
/// its collation the database's, so both are repeated.
pub fn retype_column(
    schema: &str,
    table: &str,
    name: &str,
    data_type: &str,
    collation: Option<&str>,
    not_null: bool,
) -> String {
    let data_type = match collation {
        Some(collation) if takes_collation(data_type) => {
            format!("{data_type} collate {collation}")
        }
        _ => data_type.to_owned(),
    };
    format!(
        "{} alter column {} {}",
        alter_table(schema, table),
        quote(name),
        with_nullability(&data_type, not_null)
    )
}

/// [`retype_column`] for a column whose default is `expression`: `alter`, what that
/// wrote, with the default constraint taken off and added back around it.
pub fn retype_column_keeping_default(
    schema: &str,
    table: &str,
    name: &str,
    expression: &str,
    alter: &str,
) -> String {
    without_default(schema, table, name, alter, Some(expression))
}

/// The column goes with its default constraint, which would otherwise hold it.
pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    let drop = format!("{} drop column {}", alter_table(schema, table), quote(name));
    without_default(schema, table, name, &drop, None)
}

pub fn add_check(schema: &str, table: &str, expression: &str) -> String {
    format!("{} add check ({expression})", alter_table(schema, table))
}

/// `data_type` followed by what it says about nulls. Left unsaid, the session's
/// `ANSI_NULL_DFLT_ON` would decide. A computed column (`as ...`) takes its nullability
/// from its expression, and a type that already ends in `null` has said it.
pub(super) fn with_nullability(data_type: &str, not_null: bool) -> String {
    if not_null {
        return format!("{data_type} not null");
    }
    let mut words = data_type.split_whitespace();
    let computed = words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("as"));
    let said = data_type
        .split_whitespace()
        .next_back()
        .is_some_and(|word| word.eq_ignore_ascii_case("null"));
    if computed || said {
        data_type.to_owned()
    } else {
        format!("{data_type} null")
    }
}

/// Whether the column's collation goes with `data_type`: a text type that does not name
/// its own.
fn takes_collation(data_type: &str) -> bool {
    let data_type = data_type.to_ascii_lowercase();
    let first = data_type
        .trim_start_matches(|c: char| c.is_whitespace() || c == '[')
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    matches!(
        first,
        "char"
            | "character"
            | "varchar"
            | "nchar"
            | "nvarchar"
            | "national"
            | "text"
            | "ntext"
            | "sysname"
    ) && !data_type.contains("collate")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closing bracket, a dot and a quote.
    const ODD: &str = "a]b.c'd";

    #[test]
    fn renames_through_a_bracketed_name_inside_a_literal() {
        assert_eq!(
            rename_column("dbo", "t", "old", "new"),
            "exec sp_rename N'[dbo].[t].[old]', N'new', 'COLUMN'"
        );
        assert_eq!(
            rename_column("s'1", "t.2", ODD, ODD),
            "exec sp_rename N'[s''1].[t.2].[a]]b.c''d]', N'a]b.c''d', 'COLUMN'"
        );
    }

    #[test]
    fn renames_keeping_a_backslash_before_a_line_break() {
        assert_eq!(
            rename_column("dbo", "t", "a\\\nb'", "c\\\r\nd'"),
            "exec sp_rename N'[dbo].[t].[a\\\\\n\nb'']', N'c\\\\\r\n\r\nd''', 'COLUMN'"
        );
    }

    #[test]
    fn adds_drops_and_checks_with_every_name_in_brackets() {
        let column = |not_null| Column {
            name: ODD.to_owned(),
            data_type: "date".to_owned(),
            not_null,
        };
        assert_eq!(
            add_column("dbo", "order", &column(false)),
            "alter table [dbo].[order] add [a]]b.c'd] date null"
        );
        assert_eq!(
            add_column("dbo", "order", &column(true)),
            "alter table [dbo].[order] add [a]]b.c'd] date not null"
        );
        let dropped = drop_column("dbo", "order", ODD);
        assert!(dropped.contains("columnproperty(parent_object_id, N'a]b.c''d', 'ColumnId')"));
        assert!(dropped.ends_with(
            "if @default is not null exec (@sql)\n\
             alter table [dbo].[order] drop column [a]]b.c'd]"
        ));
        assert_eq!(
            add_check("dbo", "order", "n > 0"),
            "alter table [dbo].[order] add check (n > 0)"
        );
    }

    #[test]
    fn numbers_from_the_seed_by_the_step() {
        for (start, step, written) in [
            ("", "", "identity(1, 1)"),
            ("100", "", "identity(100, 1)"),
            ("", "-5", "identity(1, -5)"),
        ] {
            let identity = Identity {
                start: start.to_owned(),
                step: step.to_owned(),
                ..Identity::default()
            };
            assert_eq!(identity_clause(&identity), written);
        }
    }

    #[test]
    fn retypes_repeating_nullability() {
        assert_eq!(
            retype_column("dbo", "t", "n", "bigint", None, false),
            "alter table [dbo].[t] alter column [n] bigint null"
        );
        assert_eq!(
            retype_column("dbo", "t", ODD, "bigint", None, true),
            "alter table [dbo].[t] alter column [a]]b.c'd] bigint not null"
        );
    }

    #[test]
    fn repeats_the_collation_only_where_the_new_type_takes_it() {
        let retyped = |data_type: &str| {
            retype_column("s", "t", "c", data_type, Some("Latin1_General_BIN2"), false)
                .strip_prefix("alter table [s].[t] alter column [c] ")
                .expect("alters the column")
                .to_owned()
        };
        for data_type in ["CHAR(3)", "[nvarchar](max)", "sysname", "text"] {
            assert_eq!(
                retyped(data_type),
                format!("{data_type} collate Latin1_General_BIN2 null")
            );
        }
        for data_type in ["int", "varbinary(8)", "xml", "[dbo].[code]"] {
            assert_eq!(retyped(data_type), format!("{data_type} null"));
        }
        assert_eq!(
            retyped("varchar(9) COLLATE Latin1_General_CI_AS"),
            "varchar(9) COLLATE Latin1_General_CI_AS null"
        );
    }

    #[test]
    fn says_null_only_where_the_type_leaves_it_unsaid() {
        for (data_type, written) in [
            ("int", "int null"),
            ("int default 0", "int default 0 null"),
            ("int NULL", "int NULL"),
            ("as (a + 1)", "as (a + 1)"),
        ] {
            assert_eq!(with_nullability(data_type, false), written);
        }
    }
}

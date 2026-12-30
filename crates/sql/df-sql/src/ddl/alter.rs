//! Statements that change the columns and constraints of an existing table, one change
//! each. Column types and check expressions pass through unchanged, as in `create`.

use super::create::{
    Column, Constraint, ForeignKey, column_definition, constraint_definition, foreign_key_element,
    primary_key_element, unique_element,
};
use crate::quote::{Quote, ident, qualified, qualified_with};

pub fn rename_column(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    rename_column_with(ident, schema, table, name, new_name)
}

pub(super) fn rename_column_with(
    quote: Quote,
    schema: &str,
    table: &str,
    name: &str,
    new_name: &str,
) -> String {
    let change = format!("rename column {} to {}", quote(name), quote(new_name));
    alter_table(quote, schema, table, &change)
}

pub fn add_column(schema: &str, table: &str, column: &Column) -> String {
    add_column_with(ident, schema, table, column)
}

pub(super) fn add_column_with(quote: Quote, schema: &str, table: &str, column: &Column) -> String {
    let change = format!("add column {}", column_definition(column, quote));
    alter_table(quote, schema, table, &change)
}

pub fn retype_column(schema: &str, table: &str, name: &str, data_type: &str) -> String {
    alter_column(schema, table, name, &format!("type {data_type}"))
}

pub fn set_not_null(schema: &str, table: &str, name: &str) -> String {
    alter_column(schema, table, name, "set not null")
}

pub fn drop_not_null(schema: &str, table: &str, name: &str) -> String {
    alter_column(schema, table, name, "drop not null")
}

pub fn set_default(schema: &str, table: &str, name: &str, expression: &str) -> String {
    alter_column(schema, table, name, &format!("set default {expression}"))
}

pub fn drop_default(schema: &str, table: &str, name: &str) -> String {
    alter_column(schema, table, name, "drop default")
}

pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    drop_column_with(ident, schema, table, name)
}

pub(super) fn drop_column_with(quote: Quote, schema: &str, table: &str, name: &str) -> String {
    let change = format!("drop column {}", quote(name));
    alter_table(quote, schema, table, &change)
}

/// The constraint is left unnamed, so the server names it by its own convention.
pub fn add_check(schema: &str, table: &str, expression: &str) -> String {
    add_check_with(ident, schema, table, expression)
}

pub(super) fn add_check_with(quote: Quote, schema: &str, table: &str, expression: &str) -> String {
    alter_table(quote, schema, table, &format!("add check ({expression})"))
}

pub fn add_constraint(schema: &str, table: &str, constraint: &Constraint) -> String {
    add_constraint_with(ident, schema, table, constraint)
}

pub(super) fn add_constraint_with(
    quote: Quote,
    schema: &str,
    table: &str,
    constraint: &Constraint,
) -> String {
    let change = format!("add {}", constraint_definition(constraint, quote));
    alter_table(quote, schema, table, &change)
}

pub fn add_primary_key(schema: &str, table: &str, columns: &[String]) -> String {
    add_element_with(ident, schema, table, &primary_key_element(columns, ident))
}

pub fn add_unique(schema: &str, table: &str, columns: &[String]) -> String {
    add_element_with(ident, schema, table, &unique_element(columns, ident))
}

pub fn add_foreign_key(schema: &str, table: &str, key: &ForeignKey) -> String {
    let referenced = qualified(&key.ref_schema, &key.ref_table);
    let element = foreign_key_element(key, &referenced, ident);
    add_element_with(ident, schema, table, &element)
}

/// Drops a key, a foreign key or a check by its name.
pub fn drop_constraint(schema: &str, table: &str, name: &str) -> String {
    drop_constraint_with(ident, schema, table, name)
}

pub(super) fn drop_constraint_with(quote: Quote, schema: &str, table: &str, name: &str) -> String {
    let change = format!("drop constraint {}", quote(name));
    alter_table(quote, schema, table, &change)
}

pub(super) fn add_element_with(quote: Quote, schema: &str, table: &str, element: &str) -> String {
    alter_table(quote, schema, table, &format!("add {element}"))
}

fn alter_column(schema: &str, table: &str, name: &str, change: &str) -> String {
    let change = format!("alter column {} {change}", ident(name));
    alter_table(ident, schema, table, &change)
}

fn alter_table(quote: Quote, schema: &str, table: &str, change: &str) -> String {
    let table = qualified_with(quote, schema, table);
    format!("alter table {table} {change}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, data_type: &str, not_null: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            not_null,
        }
    }

    #[test]
    fn renames_a_column() {
        let cases = [
            (
                ("s", "t", "old_name", "new_name"),
                "alter table s.t rename column old_name to new_name",
            ),
            (
                ("Sales", "order", "user", "a\"b"),
                "alter table \"Sales\".\"order\" rename column \"user\" to \"a\"\"b\"",
            ),
        ];
        for ((schema, table, name, new_name), expected) in cases {
            assert_eq!(rename_column(schema, table, name, new_name), expected);
        }
    }

    #[test]
    fn adds_a_column() {
        let cases = [
            (
                column("added", "date", false),
                "alter table s.t add column added date",
            ),
            (
                column("Full Name", "varchar(10)", true),
                "alter table s.t add column \"Full Name\" varchar(10) not null",
            ),
        ];
        for (column, expected) in cases {
            assert_eq!(add_column("s", "t", &column), expected);
        }
    }

    #[test]
    fn retypes_a_column() {
        let cases = [
            ("n", "bigint", "alter table s.t alter column n type bigint"),
            (
                "Total",
                "numeric(10, 2)",
                "alter table s.t alter column \"Total\" type numeric(10, 2)",
            ),
        ];
        for (name, data_type, expected) in cases {
            assert_eq!(retype_column("s", "t", name, data_type), expected);
        }
    }

    #[test]
    fn sets_and_drops_nullability_and_defaults() {
        let cases = [
            (
                set_not_null("s", "t", "n"),
                "alter table s.t alter column n set not null",
            ),
            (
                drop_not_null("s", "t", "N"),
                "alter table s.t alter column \"N\" drop not null",
            ),
            (
                set_default("s", "t", "n", "now()"),
                "alter table s.t alter column n set default now()",
            ),
            (
                drop_default("s", "t", "user"),
                "alter table s.t alter column \"user\" drop default",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn drops_a_column() {
        let cases = [
            ("gone", "alter table s.t drop column gone"),
            ("select", "alter table s.t drop column \"select\""),
        ];
        for (name, expected) in cases {
            assert_eq!(drop_column("s", "t", name), expected);
        }
    }

    #[test]
    fn adds_a_named_constraint() {
        let constraint = Constraint {
            name: "t_a_fkey".to_owned(),
            definition: "FOREIGN KEY (a) REFERENCES s.u(id)".to_owned(),
        };
        assert_eq!(
            add_constraint("s", "t", &constraint),
            "alter table s.t add constraint t_a_fkey FOREIGN KEY (a) REFERENCES s.u(id)"
        );
    }

    #[test]
    fn adds_an_unnamed_check() {
        let cases = [
            (("s", "t", "n >= 0"), "alter table s.t add check (n >= 0)"),
            (
                ("s", "My Table", "\"A\" <> ''"),
                "alter table s.\"My Table\" add check (\"A\" <> '')",
            ),
        ];
        for ((schema, table, expression), expected) in cases {
            assert_eq!(add_check(schema, table, expression), expected);
        }
    }
}

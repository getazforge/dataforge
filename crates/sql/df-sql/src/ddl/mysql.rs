//! The statements MySQL writes differently. Renaming, adding and dropping a column and
//! adding a check have PostgreSQL's syntax (8.0.16 and later).
//!
//! Every name is in backticks: MySQL's keywords are not PostgreSQL's.

use std::borrow::Cow;

use super::alter::{add_check_with, add_column_with, drop_column_with, rename_column_with};
use super::create::{Column, Index, Partitioning, TableDesign, names, table_statement};
use crate::quote::{mysql_ident, qualified_with};

pub fn create_table(design: &TableDesign) -> String {
    table_statement(design, &Partitioning::default(), quote, |key| {
        qualified_with(quote, &key.ref_schema, &key.ref_table)
    })
}

/// The non-unique index a table design asks for. Its name is bare: it lives in its table.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    format!(
        "create index {} on {} ({})",
        quote(&index.name),
        qualified_with(quote, schema, table),
        names(&index.columns, quote)
    )
}

pub fn rename_column(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    rename_column_with(quote, schema, table, name, new_name)
}

pub fn add_column(schema: &str, table: &str, column: &Column) -> String {
    add_column_with(quote, schema, table, column)
}

/// `modify column` redefines the whole column: a `not null`, default or comment that
/// `data_type` does not repeat is lost.
pub fn retype_column(schema: &str, table: &str, name: &str, data_type: &str) -> String {
    format!(
        "alter table {} modify column {} {data_type}",
        qualified_with(quote, schema, table),
        quote(name)
    )
}

pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    drop_column_with(quote, schema, table, name)
}

pub fn add_check(schema: &str, table: &str, expression: &str) -> String {
    add_check_with(quote, schema, table, expression)
}

/// A string literal as MySQL reads it, where a backslash escapes.
pub fn literal(value: &str) -> String {
    crate::quote::literal(&value.replace('\\', "\\\\"))
}

fn quote(name: &str) -> Cow<'_, str> {
    Cow::Owned(mysql_ident(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddl::{Constraint, ForeignKey};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn column(name: &str, data_type: &str, not_null: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            not_null,
        }
    }

    #[test]
    fn creates_a_table_with_every_name_in_backticks() {
        let design = TableDesign {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            columns: vec![column("id", "int", true), column("a`b", "int", false)],
            primary_key: strings(&["id"]),
            foreign_keys: vec![ForeignKey {
                columns: strings(&["a`b"]),
                ref_schema: "other".to_owned(),
                ref_table: "key".to_owned(),
                ref_columns: strings(&["id"]),
            }],
            checks: strings(&["id > 0"]),
            constraints: vec![Constraint {
                name: "rank".to_owned(),
                definition: "unique (id)".to_owned(),
            }],
            ..TableDesign::default()
        };
        assert_eq!(
            create_table(&design),
            "create table `shop`.`order` (\n    `id` int not null,\n    `a``b` int,\n    \
             primary key (`id`),\n    \
             foreign key (`a``b`) references `other`.`key` (`id`),\n    \
             check (id > 0),\n    constraint `rank` unique (id)\n)"
        );
    }

    #[test]
    fn indexes_the_qualified_table_under_a_bare_name() {
        let index = Index {
            name: "By Name".to_owned(),
            columns: strings(&["last", "first"]),
        };
        assert_eq!(
            create_design_index("shop", "t", &index),
            "create index `By Name` on `shop`.`t` (`last`, `first`)"
        );
    }

    #[test]
    fn changes_an_existing_table() {
        let cases = [
            (
                rename_column("shop", "t", "old_name", "new_name"),
                "alter table `shop`.`t` rename column `old_name` to `new_name`",
            ),
            (
                add_column("shop", "t", &column("added", "date", false)),
                "alter table `shop`.`t` add column `added` date",
            ),
            (
                add_column("shop", "t", &column("n", "int", true)),
                "alter table `shop`.`t` add column `n` int not null",
            ),
            (
                drop_column("shop", "t", "gone"),
                "alter table `shop`.`t` drop column `gone`",
            ),
            (
                add_check("shop", "t", "n >= 0"),
                "alter table `shop`.`t` add check (n >= 0)",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    /// The column's `not null`, default and comment are not repeated.
    #[test]
    fn retypes_a_column_by_its_new_type_alone() {
        assert_eq!(
            retype_column("shop", "t", "n", "bigint"),
            "alter table `shop`.`t` modify column `n` bigint"
        );
    }
}

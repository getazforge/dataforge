//! The statements MySQL writes differently. Renaming, adding and dropping a column,
//! adding a check and dropping a table or a view have PostgreSQL's syntax (8.0.16 and
//! later).
//!
//! Every name is in backticks: MySQL's keywords are not PostgreSQL's.

use std::borrow::Cow;

use super::alter::{add_check_with, add_column_with, drop_column_with, rename_column_with};
use super::create::{Column, Index, Partitioning, TableDesign, names, table_statement};
use super::object::drop_statement;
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

/// What a column has besides its name and type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnAttributes {
    /// Set when it differs from the table's.
    pub collation: Option<String>,
    pub not_null: bool,
    pub value: ColumnValue,
    pub comment: Option<String>,
}

/// Where a column's value comes from when a row does not give one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ColumnValue {
    #[default]
    Unset,
    /// What follows `default`, as SQL: it may carry an `on update` clause.
    Default(String),
    Generated {
        expression: String,
        stored: bool,
    },
    AutoIncrement,
}

/// `modify column` redefines the whole column, so what the column has is repeated:
/// MySQL drops whatever the statement leaves out.
pub fn retype_column(
    schema: &str,
    table: &str,
    name: &str,
    data_type: &str,
    attributes: &ColumnAttributes,
) -> String {
    let mut statement = format!(
        "alter table {} modify column {} {data_type}",
        qualified_with(quote, schema, table),
        quote(name)
    );
    if let Some(collation) = attributes.collation.as_deref()
        && takes_collation(data_type)
    {
        statement += &format!(" collate {collation}");
    }
    if let ColumnValue::Generated { expression, stored } = &attributes.value {
        let kind = if *stored { "stored" } else { "virtual" };
        statement += &format!(" generated always as ({expression}) {kind}");
    }
    if attributes.not_null {
        statement += " not null";
    }
    match &attributes.value {
        ColumnValue::Default(value) => statement += &format!(" default {value}"),
        ColumnValue::AutoIncrement => statement += " auto_increment",
        ColumnValue::Unset | ColumnValue::Generated { .. } => {}
    }
    if let Some(comment) = &attributes.comment {
        statement += &format!(" comment {}", literal(comment));
    }
    statement
}

/// Whether the column's collation goes with `data_type`: a text type that does not name
/// its own. MySQL refuses a second `collate`, and a collation of another character set.
fn takes_collation(data_type: &str) -> bool {
    let data_type = data_type.trim().to_ascii_lowercase();
    let end = data_type
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(data_type.len());
    matches!(
        &data_type[..end],
        "char"
            | "character"
            | "varchar"
            | "nchar"
            | "nvarchar"
            | "national"
            | "tinytext"
            | "text"
            | "mediumtext"
            | "longtext"
            | "long"
            | "enum"
            | "set"
    ) && !["collate", "character set", "charset"]
        .iter()
        .any(|clause| data_type.contains(clause))
}

/// A string literal as MySQL reads it, where a backslash escapes.
pub fn literal(value: &str) -> String {
    crate::quote::literal(&value.replace('\\', "\\\\"))
}

pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    drop_column_with(quote, schema, table, name)
}

pub fn add_check(schema: &str, table: &str, expression: &str) -> String {
    add_check_with(quote, schema, table, expression)
}

pub fn drop_table(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("table", &name, if_exists, false)
}

pub fn drop_view(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("view", &name, if_exists, false)
}

/// MySQL's schema is its database. It goes with everything in it: there is no `cascade`
/// to ask for that, nor to withhold.
pub fn drop_database(name: &str, if_exists: bool) -> String {
    drop_statement("database", &quote(name), if_exists, false)
}

/// Always resets the table's `auto_increment`.
pub fn truncate_table(schema: &str, name: &str) -> String {
    format!("truncate table {}", qualified_with(quote, schema, name))
}

/// Renames a table or a view, which stays in its database: `new_name` is a bare name.
pub fn rename_table(schema: &str, name: &str, new_name: &str) -> String {
    format!(
        "rename table {} to {}",
        qualified_with(quote, schema, name),
        qualified_with(quote, schema, new_name)
    )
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

    fn retyped(data_type: &str, attributes: ColumnAttributes) -> String {
        retype_column("shop", "t", "n", data_type, &attributes)
            .strip_prefix("alter table `shop`.`t` modify column `n` ")
            .expect("modifies the column")
            .to_owned()
    }

    fn valued(value: ColumnValue) -> ColumnAttributes {
        ColumnAttributes {
            value,
            ..ColumnAttributes::default()
        }
    }

    #[test]
    fn retypes_a_plain_column_by_its_new_type_alone() {
        assert_eq!(retyped("bigint", ColumnAttributes::default()), "bigint");
    }

    #[test]
    fn repeats_each_attribute() {
        let collation = ColumnAttributes {
            collation: Some("utf8mb4_bin".to_owned()),
            ..ColumnAttributes::default()
        };
        let not_null = ColumnAttributes {
            not_null: true,
            ..ColumnAttributes::default()
        };
        let comment = ColumnAttributes {
            comment: Some(r"it's a \ path".to_owned()),
            ..ColumnAttributes::default()
        };
        let generated = |stored| {
            valued(ColumnValue::Generated {
                expression: "`a` + 1".to_owned(),
                stored,
            })
        };
        let cases = [
            (retyped("text", collation), "text collate utf8mb4_bin"),
            (retyped("bigint", not_null), "bigint not null"),
            (
                retyped("bigint", valued(ColumnValue::Default("'7'".to_owned()))),
                "bigint default '7'",
            ),
            (
                retyped("bigint", valued(ColumnValue::AutoIncrement)),
                "bigint auto_increment",
            ),
            (
                retyped("bigint", comment),
                r"bigint comment 'it''s a \\ path'",
            ),
            (
                retyped("bigint", generated(false)),
                "bigint generated always as (`a` + 1) virtual",
            ),
            (
                retyped("bigint", generated(true)),
                "bigint generated always as (`a` + 1) stored",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn repeats_every_attribute_together_on_an_odd_name() {
        let mut attributes = ColumnAttributes {
            collation: Some("latin1_bin".to_owned()),
            not_null: true,
            value: ColumnValue::Default("'x'".to_owned()),
            comment: Some("c".to_owned()),
        };
        assert_eq!(
            retype_column("shop", "order", "a`; b", "varchar(30)", &attributes),
            "alter table `shop`.`order` modify column `a``; b` varchar(30) \
             collate latin1_bin not null default 'x' comment 'c'"
        );

        attributes.value = ColumnValue::Generated {
            expression: "upper(`b`)".to_owned(),
            stored: true,
        };
        assert_eq!(
            retyped("varchar(30)", attributes),
            "varchar(30) collate latin1_bin generated always as (upper(`b`)) stored \
             not null comment 'c'"
        );
    }

    #[test]
    fn leaves_the_collation_out_where_the_new_type_cannot_take_it() {
        let collated = ColumnAttributes {
            collation: Some("utf8mb4_bin".to_owned()),
            ..ColumnAttributes::default()
        };
        for data_type in [
            "int",
            "varbinary(8)",
            "json",
            "varchar(9) collate latin1_bin",
            "text CHARACTER SET latin1",
        ] {
            assert_eq!(retyped(data_type, collated.clone()), data_type);
        }
        for data_type in ["CHAR(3)", "enum('a')", "longtext"] {
            assert_eq!(
                retyped(data_type, collated.clone()),
                format!("{data_type} collate utf8mb4_bin")
            );
        }
    }
}

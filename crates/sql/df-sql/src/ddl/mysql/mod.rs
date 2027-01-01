//! The statements MySQL writes differently. Renaming, adding and dropping a column,
//! adding a check and dropping a table or a view have PostgreSQL's syntax (8.0.16 and
//! later).
//!
//! Every name is in backticks: MySQL's keywords are not PostgreSQL's.

mod column;
mod sequence;
mod table;
mod view;

use std::borrow::Cow;

pub use column::{
    ColumnAttributes, ColumnValue, column, literal, primary_key_column, retype_column,
};
pub use sequence::create_sequence;
pub use table::{TableIndex, create_design_index, create_table, create_table_with_indexes};
pub use view::{ViewClauses, create_view};

use super::alter::{
    add_check_with, add_column_with, add_constraint_with, add_element_with, drop_column_with,
    drop_constraint_with, rename_column_with,
};
use super::create::{Column, Constraint};
use super::key::{ForeignKey, TableKey, foreign_key_element, primary_key_element, unique_element};
use super::object::drop_statement;
use super::routine::RoutineKind;
use crate::quote::{mysql_ident, qualified_with};

pub fn rename_column(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    rename_column_with(quote, schema, table, name, new_name)
}

pub fn add_column(schema: &str, table: &str, column: &Column) -> String {
    add_column_with(quote, schema, table, column)
}

pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    drop_column_with(quote, schema, table, name)
}

pub fn add_check(schema: &str, table: &str, expression: &str) -> String {
    add_check_with(quote, schema, table, expression)
}

pub fn add_constraint(schema: &str, table: &str, constraint: &Constraint) -> String {
    add_constraint_with(quote, schema, table, constraint)
}

pub fn add_primary_key(schema: &str, table: &str, key: &TableKey) -> String {
    add_element_with(quote, schema, table, &primary_key_element(key, quote))
}

pub fn add_unique(schema: &str, table: &str, key: &TableKey) -> String {
    add_element_with(quote, schema, table, &unique_element(key, quote))
}

pub fn add_foreign_key(schema: &str, table: &str, key: &ForeignKey) -> String {
    let referenced = qualified_with(quote, &key.ref_schema, &key.ref_table);
    let element = foreign_key_element(key, &referenced, quote);
    add_element_with(quote, schema, table, &element)
}

pub fn drop_primary_key(schema: &str, table: &str) -> String {
    let table = qualified_with(quote, schema, table);
    format!("alter table {table} drop primary key")
}

/// Renames an index, and with it the unique constraint it is. A foreign key cannot be
/// renamed.
pub fn rename_index(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    let table = qualified_with(quote, schema, table);
    format!(
        "alter table {table} rename index {} to {}",
        quote(name),
        quote(new_name)
    )
}

/// Drops an index, and with it the unique constraint it is.
pub fn drop_index(schema: &str, table: &str, name: &str) -> String {
    let table = qualified_with(quote, schema, table);
    format!("alter table {table} drop index {}", quote(name))
}

pub fn drop_foreign_key(schema: &str, table: &str, name: &str) -> String {
    let table = qualified_with(quote, schema, table);
    format!("alter table {table} drop foreign key {}", quote(name))
}

/// Drops a check by its name (MySQL 8.0.19 and later, and MariaDB).
pub fn drop_constraint(schema: &str, table: &str, name: &str) -> String {
    drop_constraint_with(quote, schema, table, name)
}

/// `character_set` and `collation` are what the database's tables get when they name
/// none, as the catalog names them.
pub fn create_database(name: &str, character_set: &str, collation: &str) -> String {
    format!(
        "create database {} character set {character_set} collate {collation}",
        quote(name)
    )
}

pub fn drop_table(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("table", &name, if_exists, false)
}

pub fn drop_view(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("view", &name, if_exists, false)
}

/// MySQL has no overloads, so the name alone picks the routine.
pub fn drop_routine(kind: RoutineKind, schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement(kind.keyword(), &name, if_exists, false)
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
    use crate::ddl::ReferentialAction;

    fn added(name: &str, data_type: &str, not_null: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            not_null,
        }
    }

    #[test]
    fn drops_a_routine_by_its_name() {
        let cases = [
            (
                drop_routine(RoutineKind::Function, "shop", "f", false),
                "drop function `shop`.`f`",
            ),
            (
                drop_routine(RoutineKind::Procedure, "my shop", "a`b", true),
                "drop procedure if exists `my shop`.`a``b`",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn changes_an_existing_table() {
        let unique = TableKey {
            name: "o`ne".to_owned(),
            columns: vec!["a".to_owned()],
        };
        let foreign = ForeignKey {
            name: "t_f".to_owned(),
            columns: vec!["a".to_owned()],
            ref_schema: "s".to_owned(),
            ref_table: "p".to_owned(),
            ref_columns: vec!["id".to_owned()],
            on_delete: Some(ReferentialAction::Restrict),
            on_update: Some(ReferentialAction::SetNull),
        };
        let cases = [
            (
                rename_column("shop", "t", "old_name", "new_name"),
                "alter table `shop`.`t` rename column `old_name` to `new_name`",
            ),
            (
                add_column("shop", "t", &added("added", "date", false)),
                "alter table `shop`.`t` add column `added` date",
            ),
            (
                add_column("shop", "t", &added("n", "int", true)),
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
            (
                add_constraint(
                    "shop",
                    "t",
                    &Constraint {
                        name: "to`u".to_owned(),
                        definition: "FOREIGN KEY (`u`) REFERENCES `shop`.`u` (`id`)".to_owned(),
                    },
                ),
                "alter table `shop`.`t` add constraint `to``u` \
                 FOREIGN KEY (`u`) REFERENCES `shop`.`u` (`id`)",
            ),
            (
                add_unique("shop", "t", &unique),
                "alter table `shop`.`t` add constraint `o``ne` unique (`a`)",
            ),
            (
                rename_index("shop", "t", "o`ne", "two"),
                "alter table `shop`.`t` rename index `o``ne` to `two`",
            ),
            (
                add_foreign_key("shop", "t", &foreign),
                "alter table `shop`.`t` add constraint `t_f` foreign key (`a`) \
                 references `s`.`p` (`id`) on delete restrict on update set null",
            ),
            (
                create_database("my shop", "latin1", "latin1_general_ci"),
                "create database `my shop` character set latin1 collate latin1_general_ci",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

//! The statements SQLite writes differently. It qualifies the object being created, never
//! the table that object points at. Renaming, adding and dropping a column have
//! PostgreSQL's syntax (3.35 and later).
//!
//! Every name is quoted: SQLite reserves words PostgreSQL doesn't, such as `index` and
//! `set`.

use std::borrow::Cow;

use super::alter::{add_column_with, drop_column_with, rename_column_with};
use super::create::{Column, Index, Partitioning, TableDesign, names, table_statement};
use super::key::{ForeignKey, constraint_name};
use super::object::{drop_statement, rename_statement};
use super::view::view_query;
use crate::Dialect;
use crate::quote::{qualified_with, quoted_ident};

/// A foreign key stays within its table's schema, so the referenced table is bare. One
/// that names another schema keeps it: SQLite then refuses the script instead of
/// referencing a namesake.
pub fn create_table(design: &TableDesign) -> String {
    let referenced = |key: &ForeignKey| referenced_table(&design.schema, key);
    table_statement(design, &Partitioning::default(), quote, referenced, [])
}

/// What follows the type of an `integer` column that is the whole primary key, called
/// `key` unless that is blank. SQLite takes `autoincrement` nowhere else, so the table
/// declares no primary key besides.
pub fn autoincrement_clause(key: &str) -> String {
    constraint_name(key, quote) + "primary key autoincrement"
}

/// The index a table design asks for.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    format!(
        "create {}index {} on {} ({})",
        if index.unique { "unique " } else { "" },
        qualified_with(quote, schema, &index.name),
        quote(table),
        names(&index.columns, quote)
    )
}

pub fn drop_index(schema: &str, name: &str) -> String {
    format!("drop index {}", qualified_with(quote, schema, name))
}

pub fn rename_column(schema: &str, table: &str, name: &str, new_name: &str) -> String {
    rename_column_with(quote, schema, table, name, new_name)
}

pub fn add_column(schema: &str, table: &str, column: &Column) -> String {
    add_column_with(quote, schema, table, column)
}

pub fn drop_column(schema: &str, table: &str, name: &str) -> String {
    drop_column_with(quote, schema, table, name)
}

pub fn drop_table(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("table", &name, if_exists, false)
}

/// `column_list` is the view's column names, quoted and in parentheses. It and `source`
/// pass through unchanged.
pub fn create_view(schema: &str, name: &str, column_list: Option<&str>, source: &str) -> String {
    let columns = column_list.map_or_else(String::new, |columns| format!(" {columns}"));
    format!(
        "create view {}{columns} as\n{}",
        qualified_with(quote, schema, name),
        view_query(Dialect::Sqlite, source)
    )
}

pub fn drop_view(schema: &str, name: &str, if_exists: bool) -> String {
    let name = qualified_with(quote, schema, name);
    drop_statement("view", &name, if_exists, false)
}

/// SQLite has no `truncate`. A `delete` fires the table's delete triggers, and its foreign
/// key actions reach the rows that reference it.
pub fn truncate_table(schema: &str, name: &str) -> String {
    format!("delete from {}", qualified_with(quote, schema, name))
}

/// The table stays in its schema: `new_name` is a bare name.
pub fn rename_table(schema: &str, name: &str, new_name: &str) -> String {
    let name = qualified_with(quote, schema, name);
    rename_statement("table", &name, &quote(new_name))
}

fn quote(name: &str) -> Cow<'_, str> {
    Cow::Owned(quoted_ident(name))
}

fn referenced_table(schema: &str, key: &ForeignKey) -> String {
    if key.ref_schema == schema {
        quote(&key.ref_table).into_owned()
    } else {
        qualified_with(quote, &key.ref_schema, &key.ref_table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddl::{Constraint, ReferentialAction, TableKey};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn column(name: &str) -> Column {
        Column {
            name: name.to_owned(),
            data_type: "integer".to_owned(),
            not_null: false,
        }
    }

    fn design(table: &str, columns: &[&str], references: (&str, &str)) -> TableDesign {
        TableDesign {
            schema: "main".to_owned(),
            table: table.to_owned(),
            columns: columns.iter().map(|name| column(name)).collect(),
            foreign_keys: vec![ForeignKey {
                columns: strings(columns),
                ref_schema: references.0.to_owned(),
                ref_table: references.1.to_owned(),
                ref_columns: strings(columns),
                ..ForeignKey::default()
            }],
            ..TableDesign::default()
        }
    }

    #[test]
    fn quotes_every_name_of_a_table() {
        let keyed = TableDesign {
            primary_key: TableKey::unnamed(strings(&["set"])),
            constraints: vec![Constraint {
                name: "transaction".to_owned(),
                definition: "unique (\"set\")".to_owned(),
            }],
            ..design("index", &["set"], ("main", "plan"))
        };
        let cases = [
            (
                keyed,
                "create table \"main\".\"index\" (\n    \"set\" integer,\n    \
                 primary key (\"set\"),\n    \
                 foreign key (\"set\") references \"plan\" (\"set\"),\n    \
                 constraint \"transaction\" unique (\"set\")\n)",
            ),
            (
                design("a\"b", &["c\"d", "e"], ("main", "f\"g")),
                "create table \"main\".\"a\"\"b\" (\n    \"c\"\"d\" integer,\n    \
                 \"e\" integer,\n    \
                 foreign key (\"c\"\"d\", \"e\") references \"f\"\"g\" (\"c\"\"d\", \"e\")\n)",
            ),
            (
                design("child", &["a"], ("other", "parent")),
                "create table \"main\".\"child\" (\n    \"a\" integer,\n    \
                 foreign key (\"a\") references \"other\".\"parent\" (\"a\")\n)",
            ),
        ];
        for (design, expected) in cases {
            assert_eq!(create_table(&design), expected);
        }
    }

    #[test]
    fn names_the_keys_and_says_their_actions() {
        let mut named = design("t", &["a"], ("main", "p"));
        named.unique_keys = vec![TableKey {
            name: "one".to_owned(),
            columns: strings(&["a"]),
        }];
        named.foreign_keys[0].name = "to p".to_owned();
        named.foreign_keys[0].on_delete = Some(ReferentialAction::SetDefault);
        assert_eq!(
            create_table(&named),
            "create table \"main\".\"t\" (\n    \"a\" integer,\n    \
             constraint \"one\" unique (\"a\"),\n    \
             constraint \"to p\" foreign key (\"a\") references \"p\" (\"a\") \
             on delete set default\n)"
        );
    }

    #[test]
    fn an_autoincrement_column_is_the_primary_key() {
        assert_eq!(autoincrement_clause(""), "primary key autoincrement");
        assert_eq!(
            autoincrement_clause("the key"),
            "constraint \"the key\" primary key autoincrement"
        );
    }

    #[test]
    fn qualifies_the_index_instead_of_its_table() {
        let cases = [
            (
                ("index", "transaction", &["set"][..]),
                "create index \"main\".\"transaction\" on \"index\" (\"set\")",
            ),
            (
                ("order", "By \"Name\"", &["last", "a\"b"][..]),
                "create index \"main\".\"By \"\"Name\"\"\" on \"order\" (\"last\", \"a\"\"b\")",
            ),
        ];
        for ((table, name, columns), expected) in cases {
            let index = Index {
                name: name.to_owned(),
                columns: strings(columns),
                unique: false,
            };
            assert_eq!(create_design_index("main", table, &index), expected);
        }
    }

    #[test]
    fn creates_a_view() {
        assert_eq!(
            create_view("main", "a\"b", None, "select 1;"),
            "create view \"main\".\"a\"\"b\" as\nselect 1"
        );
        assert_eq!(
            create_view("main", "v", Some("(x, [y])"), "select 1, 2"),
            "create view \"main\".\"v\" (x, [y]) as\nselect 1, 2"
        );
    }

    #[test]
    fn a_line_comment_that_ends_a_view_ends_its_line() {
        let cases = [
            ("select 1 -- a;\n", "select 1 -- a;\n"),
            ("select 1 /* -- a */;", "select 1 /* -- a */"),
            ("select '-- a'", "select '-- a'"),
            ("select 1 -- a\n, 2", "select 1 -- a\n, 2"),
        ];
        for (source, expected) in cases {
            assert_eq!(
                create_view("main", "v", None, source),
                format!("create view \"main\".\"v\" as\n{expected}")
            );
        }
    }

    #[test]
    fn quotes_every_name_of_a_column_change() {
        let cases = [
            (
                rename_column("main", "index", "set", "a\"b"),
                "alter table \"main\".\"index\" rename column \"set\" to \"a\"\"b\"",
            ),
            (
                add_column("main", "index", &column("transaction")),
                "alter table \"main\".\"index\" add column \"transaction\" integer",
            ),
            (
                drop_column("main", "index", "set"),
                "alter table \"main\".\"index\" drop column \"set\"",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }
}

//! `create table` and its indexes from a table design.
//!
//! Column types and check expressions are SQL the user writes: they pass through
//! unchanged, neither quoted nor validated. Every name is quoted as needed.

use super::index::create_index;
use crate::quote::{ident, qualified};

/// A table that does not exist yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDesign {
    pub schema: String,
    pub table: String,
    pub columns: Vec<Column>,
    /// Column names in key order; empty for no primary key.
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Boolean expressions, one per check constraint.
    pub checks: Vec<String>,
    pub indexes: Vec<Index>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
}

/// Constraints are left unnamed, so the server names them by its own convention.
pub fn create_table(design: &TableDesign) -> String {
    let columns = design.columns.iter().map(column_definition);
    let primary_key = (!design.primary_key.is_empty())
        .then(|| format!("primary key ({})", names(&design.primary_key)));
    let foreign_keys = design.foreign_keys.iter().map(|key| {
        format!(
            "foreign key ({}) references {} ({})",
            names(&key.columns),
            qualified(&key.ref_schema, &key.ref_table),
            names(&key.ref_columns)
        )
    });
    let checks = design
        .checks
        .iter()
        .map(|expression| format!("check ({expression})"));
    let elements: Vec<String> = columns
        .chain(primary_key)
        .chain(foreign_keys)
        .chain(checks)
        .collect();

    let name = qualified(&design.schema, &design.table);
    if elements.is_empty() {
        format!("create table {name} ()")
    } else {
        format!("create table {name} (\n    {}\n)", elements.join(",\n    "))
    }
}

/// The non-unique `btree` index a table design asks for.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    let columns = format!("({})", names(&index.columns));
    create_index(schema, table, &index.name, false, None, &columns)
}

/// A column as `create table` and `add column` declare it.
pub(super) fn column_definition(column: &Column) -> String {
    let not_null = if column.not_null { " not null" } else { "" };
    format!("{} {}{not_null}", ident(&column.name), column.data_type)
}

fn names(columns: &[String]) -> String {
    columns
        .iter()
        .map(|column| ident(column))
        .collect::<Vec<_>>()
        .join(", ")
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

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn design(schema: &str, table: &str, columns: Vec<Column>) -> TableDesign {
        TableDesign {
            schema: schema.to_owned(),
            table: table.to_owned(),
            columns,
            ..TableDesign::default()
        }
    }

    #[test]
    fn creates_the_table_the_design_describes() {
        let quoted = TableDesign {
            primary_key: strings(&["Id"]),
            ..design("Sales", "order", vec![column("Id", "int", true)])
        };
        let composite = TableDesign {
            primary_key: strings(&["a", "b"]),
            foreign_keys: vec![ForeignKey {
                columns: strings(&["a", "b"]),
                ref_schema: "s".to_owned(),
                ref_table: "p".to_owned(),
                ref_columns: strings(&["x", "y"]),
            }],
            checks: strings(&["a > 0", "b <> ''"]),
            ..design(
                "s",
                "t",
                vec![column("a", "int", true), column("b", "varchar(10)", false)],
            )
        };
        let cases = [
            (
                quoted,
                "create table \"Sales\".\"order\" (\n    \"Id\" int not null,\n    \
                 primary key (\"Id\")\n)",
            ),
            (
                composite,
                "create table s.t (\n    a int not null,\n    b varchar(10),\n    \
                 primary key (a, b),\n    foreign key (a, b) references s.p (x, y),\n    \
                 check (a > 0),\n    check (b <> '')\n)",
            ),
            (
                design("s", "t", vec![column("v", "text", false)]),
                "create table s.t (\n    v text\n)",
            ),
            (design("s", "t", Vec::new()), "create table s.t ()"),
        ];
        for (design, expected) in cases {
            assert_eq!(create_table(&design), expected);
        }
    }

    #[test]
    fn creates_an_index_on_the_table() {
        let cases = [
            ("t_a_idx", &["a"][..], "create index t_a_idx on s.t (a)"),
            (
                "By Name",
                &["last", "user"][..],
                "create index \"By Name\" on s.t (last, \"user\")",
            ),
        ];
        for (name, columns, expected) in cases {
            let index = Index {
                name: name.to_owned(),
                columns: strings(columns),
            };
            assert_eq!(create_design_index("s", "t", &index), expected);
        }
    }
}

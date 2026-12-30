//! `create table` and its indexes from a table design.
//!
//! Column types and check expressions are SQL the user writes: they pass through
//! unchanged, neither quoted nor validated. Every name is quoted as needed.

use super::index::create_index;
use crate::quote::{Quote, ident, qualified, qualified_with};

/// A table that does not exist yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDesign {
    pub schema: String,
    pub table: String,
    pub columns: Vec<Column>,
    /// Column names in key order; empty for no primary key.
    pub primary_key: Vec<String>,
    /// The columns of each unique constraint.
    pub unique_keys: Vec<Vec<String>>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Boolean expressions, one per check constraint.
    pub checks: Vec<String>,
    pub indexes: Vec<Index>,
    /// Constraints given whole, as the catalog prints them.
    pub constraints: Vec<Constraint>,
}

/// How a table takes part in declarative partitioning; nothing by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partitioning {
    /// What follows `partition by`, as SQL.
    pub by: Option<String>,
    /// Set for a partition, whose columns come from the parent.
    pub of: Option<PartitionOf>,
}

/// The parent of a partition and, as SQL, its bound: `for values ...` or `default`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionOf {
    pub schema: String,
    pub table: String,
    pub bound: String,
}

/// A named constraint; `definition` is SQL such as `UNIQUE (name)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constraint {
    pub name: String,
    pub definition: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type and the clauses that follow it. Empty in a partition, which can add
    /// clauses to a column but not type it.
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
    pub unique: bool,
}

/// The designed keys and checks are left unnamed, so the server names them by its own
/// convention.
pub fn create_table(design: &TableDesign) -> String {
    create_partitioned_table(design, &Partitioning::default())
}

/// [`create_table`] for a partitioned table, a partition or both at once.
pub fn create_partitioned_table(design: &TableDesign, partitioning: &Partitioning) -> String {
    let referenced = |key: &ForeignKey| qualified(&key.ref_schema, &key.ref_table);
    table_statement(design, partitioning, ident, referenced, [])
}

/// `create table`, with its names written by `quote` and the referenced table of each
/// foreign key by `referenced`. `more` are elements that follow the design's.
pub(super) fn table_statement(
    design: &TableDesign,
    partitioning: &Partitioning,
    quote: Quote,
    referenced: impl Fn(&ForeignKey) -> String,
    more: impl IntoIterator<Item = String>,
) -> String {
    let columns = design
        .columns
        .iter()
        .map(|column| column_definition(column, quote));
    let primary_key =
        (!design.primary_key.is_empty()).then(|| primary_key_element(&design.primary_key, quote));
    let unique_keys = design
        .unique_keys
        .iter()
        .map(|columns| unique_element(columns, quote));
    let foreign_keys = design
        .foreign_keys
        .iter()
        .map(|key| foreign_key_element(key, &referenced(key), quote));
    let checks = design
        .checks
        .iter()
        .map(|expression| format!("check ({expression})"));
    let constraints = design
        .constraints
        .iter()
        .map(|constraint| constraint_definition(constraint, quote));
    let elements: Vec<String> = columns
        .chain(primary_key)
        .chain(unique_keys)
        .chain(foreign_keys)
        .chain(checks)
        .chain(constraints)
        .chain(more)
        .collect();

    let name = qualified_with(quote, &design.schema, &design.table);
    let mut statement = format!("create table {name}");
    if let Some(parent) = &partitioning.of {
        let parent = qualified_with(quote, &parent.schema, &parent.table);
        statement.push_str(&format!(" partition of {parent}"));
    }
    if !elements.is_empty() {
        statement.push_str(&format!(" (\n    {}\n)", elements.join(",\n    ")));
    } else if partitioning.of.is_none() {
        statement.push_str(" ()");
    }
    if let Some(parent) = &partitioning.of {
        statement.push_str(&format!(" {}", parent.bound));
    }
    if let Some(key) = &partitioning.by {
        statement.push_str(&format!(" partition by {key}"));
    }
    statement
}

/// The `btree` index a table design asks for.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    let columns = format!("({})", names(&index.columns, ident));
    create_index(schema, table, &index.name, index.unique, None, &columns)
}

/// A column as `create table` and `add column` declare it.
pub(super) fn column_definition(column: &Column, quote: Quote) -> String {
    let mut definition = quote(&column.name).into_owned();
    if !column.data_type.is_empty() {
        definition.push(' ');
        definition.push_str(&column.data_type);
    }
    if column.not_null {
        definition.push_str(" not null");
    }
    definition
}

pub(super) fn constraint_definition(constraint: &Constraint, quote: Quote) -> String {
    format!(
        "constraint {} {}",
        quote(&constraint.name),
        constraint.definition
    )
}

pub(super) fn names(columns: &[String], quote: Quote) -> String {
    columns
        .iter()
        .map(|column| quote(column))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn primary_key_element(columns: &[String], quote: Quote) -> String {
    format!("primary key ({})", names(columns, quote))
}

pub(super) fn unique_element(columns: &[String], quote: Quote) -> String {
    format!("unique ({})", names(columns, quote))
}

/// `referenced` is the other table as the engine writes it here.
pub(super) fn foreign_key_element(key: &ForeignKey, referenced: &str, quote: Quote) -> String {
    format!(
        "foreign key ({}) references {referenced} ({})",
        names(&key.columns, quote),
        names(&key.ref_columns, quote)
    )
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
    fn lists_whole_constraints_by_name() {
        let design = TableDesign {
            constraints: vec![Constraint {
                name: "T key".to_owned(),
                definition: "UNIQUE (a)".to_owned(),
            }],
            ..design("s", "t", vec![column("a", "int", false)])
        };
        assert_eq!(
            create_table(&design),
            "create table s.t (\n    a int,\n    constraint \"T key\" UNIQUE (a)\n)"
        );
    }

    #[test]
    fn creates_partitioned_tables_and_partitions() {
        let parent = PartitionOf {
            schema: "s".to_owned(),
            table: "Events".to_owned(),
            bound: "FOR VALUES IN (1)".to_owned(),
        };
        let by = |key: &str| Some(key.to_owned());
        let cases = [
            (
                design("s", "t", vec![column("at", "date", false)]),
                Partitioning {
                    by: by("RANGE (at)"),
                    of: None,
                },
                "create table s.t (\n    at date\n) partition by RANGE (at)",
            ),
            (
                design("s", "t", Vec::new()),
                Partitioning {
                    by: None,
                    of: Some(parent.clone()),
                },
                "create table s.t partition of s.\"Events\" FOR VALUES IN (1)",
            ),
            (
                design(
                    "s",
                    "t",
                    vec![column("a", "default 0", true), column("b", "", true)],
                ),
                Partitioning {
                    by: by("LIST (b)"),
                    of: Some(parent),
                },
                "create table s.t partition of s.\"Events\" (\n    a default 0 not null,\n    \
                 b not null\n) FOR VALUES IN (1) partition by LIST (b)",
            ),
        ];
        for (design, partitioning, expected) in cases {
            assert_eq!(create_partitioned_table(&design, &partitioning), expected);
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
                unique: false,
            };
            assert_eq!(create_design_index("s", "t", &index), expected);
        }
    }
}

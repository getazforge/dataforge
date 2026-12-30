//! Structure compare of a schema with another one of the same database, or with DDL
//! files: the differences between their tables, and the script that turns the target
//! into the origin.
//!
//! Tables, columns and indexes are matched by name. Checks, keys and foreign keys of
//! tables that exist on both sides, column order, types, views, routines, triggers,
//! sequences, comments, owners and grants are not compared.

pub mod data;
mod ddl;
mod diff;
mod read;
mod script;

use df_driver_api::{ColumnDefault, ColumnDefinition, IndexDefinition, TableDefinition};

pub use ddl::compare_ddl;
pub use read::compare_schemas;

/// Something left out of a comparison, so never changed or dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotCompared {
    pub object: String,
    pub reason: String,
}

/// One thing the target has to change to match the origin. Definitions from the origin
/// already name the target schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Difference {
    MissingTable {
        table: String,
        definition: TableDefinition,
    },
    ExtraTable {
        table: String,
        definition: TableDefinition,
    },
    MissingColumn {
        table: String,
        column: ColumnDefinition,
    },
    ExtraColumn {
        table: String,
        name: String,
    },
    /// The type or its collation; `column` is the origin's.
    ColumnType {
        table: String,
        column: ColumnDefinition,
    },
    Nullability {
        table: String,
        name: String,
        not_null: bool,
    },
    /// Scripted only between plain defaults: a change from or to a generated or identity
    /// column is listed and left to the user.
    Default {
        table: String,
        name: String,
        from: ColumnDefault,
        to: ColumnDefault,
    },
    MissingIndex {
        table: String,
        index: IndexDefinition,
    },
    ExtraIndex {
        table: String,
        name: String,
    },
    /// Same name, another definition: replacing it means dropping it first.
    ChangedIndex {
        table: String,
        index: IndexDefinition,
    },
}

#[derive(Debug)]
pub struct Comparison {
    target: String,
    pub differences: Vec<Difference>,
    /// Tables of either side that are not ordinary ones, so were not compared.
    pub skipped: Vec<String>,
    /// What applying DDL files leaves alone; empty between two schemas of a database.
    pub not_compared: Vec<NotCompared>,
}

#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod tests;

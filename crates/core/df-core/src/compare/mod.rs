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
mod held;
mod read;
mod script;

use std::collections::BTreeSet;

use df_driver_api::{ColumnDefault, ColumnDefinition, IndexDefinition, TableDefinition};

pub use ddl::compare_ddl;
pub use read::compare_schemas;
pub use script::column_clause;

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

impl Difference {
    /// The table it is about or is in.
    pub fn table(&self) -> &str {
        match self {
            Self::MissingTable { table, .. }
            | Self::ExtraTable { table, .. }
            | Self::MissingColumn { table, .. }
            | Self::ExtraColumn { table, .. }
            | Self::ColumnType { table, .. }
            | Self::Nullability { table, .. }
            | Self::Default { table, .. }
            | Self::MissingIndex { table, .. }
            | Self::ExtraIndex { table, .. }
            | Self::ChangedIndex { table, .. } => table,
        }
    }
}

/// A table that was compared, as each side has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedTable {
    pub name: String,
    pub origin: Option<TableDefinition>,
    pub target: Option<TableDefinition>,
}

#[derive(Debug)]
pub struct Comparison {
    origin: String,
    target: String,
    /// The origin's tables, then the ones only the target has.
    pub tables: Vec<ComparedTable>,
    pub differences: Vec<Difference>,
    /// The positions in `differences` of those chosen to be left as they are; with them go
    /// the differences that [`Comparison::held_by`] gives, and the foreign keys of new
    /// tables that need them.
    pub left_out: BTreeSet<usize>,
    /// Tables of either side that are not ordinary ones, so were not compared.
    pub skipped: Vec<String>,
    /// What applying DDL files leaves alone; empty between two schemas of a database.
    pub not_compared: Vec<NotCompared>,
}

#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod tests;

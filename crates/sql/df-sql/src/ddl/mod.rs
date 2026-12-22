//! DDL text, one file per statement family. Schema and names are unquoted, as the catalog
//! stores them.

mod create;
mod table;

pub use create::{Column, ForeignKey, Index, TableDesign, create_index, create_table};
pub use table::{drop_table, rename_table, truncate_table};

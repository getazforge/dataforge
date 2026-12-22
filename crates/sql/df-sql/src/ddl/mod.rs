//! DDL text, one file per statement family. Schema and names are unquoted, as the catalog
//! stores them.

mod alter;
mod create;
mod table;
mod types;

pub use alter::{
    add_check, add_column, add_constraint, drop_column, drop_default, drop_not_null, rename_column,
    retype_column, set_default, set_not_null,
};
pub use create::{Column, Constraint, ForeignKey, Index, TableDesign, create_index, create_table};
pub use table::{drop_index, drop_table, rename_table, truncate_table};
pub use types::{create_composite, create_domain, create_enum, create_schema};

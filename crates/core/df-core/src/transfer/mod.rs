//! Moving rows between data sources: what a column holds, how it is read so that no value
//! is lost on the way, and the copy of a table (GRD-019).

mod copy;
mod types;
mod value;

pub(crate) use copy::without_utc;
pub use copy::{ColumnMap, CopyMode, CopyPlan, TableId, copy_table};
pub(crate) use value::{Class, read_columns, select, use_exact_values, use_utc};

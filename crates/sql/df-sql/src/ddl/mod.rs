//! DDL text, one file per statement family. Schema and names are unquoted, as the catalog
//! stores them.

mod alter;
mod create;
mod identity;
mod index;
mod key;
pub mod mssql;
pub mod mysql;
mod object;
mod read;
mod routine;
mod schema;
mod sequence;
pub mod sqlite;
mod table;
mod types;
mod view;

pub use alter::{
    add_check, add_column, add_constraint, add_foreign_key, add_primary_key, add_unique,
    drop_column, drop_constraint, drop_default, drop_not_null, rename_column, rename_constraint,
    retype_column, set_default, set_not_null,
};
pub use create::{
    Column, Constraint, Index, PartitionOf, Partitioning, TableDesign, create_design_index,
    create_partitioned_table, create_table,
};
pub use identity::{Identity, add_identity, alter_identity, drop_identity, identity_clause};
pub use index::{
    cluster_on_index, comment_on_index, create_index, drop_index, replica_identity_using_index,
    set_index_tablespace,
};
pub use key::{ForeignKey, ReferentialAction, TableKey};
pub use read::{Listed, check_condition, listed, mentions};
pub use routine::{
    RoutineKind, drop_routine, lowercase_keywords, rename_routine, routine_signature,
    without_terminator,
};
pub use schema::{drop_schema, rename_schema};
pub use sequence::{Sequence, alter_sequence_owned_by, comment_on_sequence, create_sequence};
pub use table::{comment_on_column, comment_on_table, drop_table, rename_table, truncate_table};
pub use types::{create_composite, create_domain, create_enum, create_schema};
pub use view::{
    comment_on_materialized_view, comment_on_view, create_materialized_view, create_view,
    drop_materialized_view, drop_view, rename_materialized_view, rename_view, replace_view,
};

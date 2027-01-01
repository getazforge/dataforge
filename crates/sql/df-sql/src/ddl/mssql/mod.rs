//! The statements SQL Server writes differently. Every name is in brackets: T-SQL's
//! keywords are not PostgreSQL's.

mod column;
mod comment;
mod constraint;
mod default;
mod object;
mod table;
mod view;

use std::borrow::Cow;

pub use column::{
    add_check, add_column, drop_column, identity_clause, rename_column, retype_column,
    retype_column_keeping_default,
};
pub use comment::add_comment;
pub use constraint::{
    add_default, add_foreign_key, add_primary_key, add_unique, drop_constraint, drop_default,
    drop_index,
};
pub use object::{drop_routine, drop_schema, drop_table, drop_view, rename_object, truncate_table};
pub use table::{create_design_index, create_table};
pub use view::{ViewClauses, create_view};

use crate::quote::{mssql_ident, qualified_with};

fn quote(name: &str) -> Cow<'_, str> {
    Cow::Owned(mssql_ident(name))
}

/// `[schema].[table]`.
fn qualified(schema: &str, table: &str) -> String {
    qualified_with(quote, schema, table)
}

fn alter_table(schema: &str, table: &str) -> String {
    format!("alter table {}", qualified(schema, table))
}

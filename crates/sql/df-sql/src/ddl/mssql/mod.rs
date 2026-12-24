//! The statements SQL Server writes differently. Every name is in brackets: T-SQL's
//! keywords are not PostgreSQL's.

mod column;
mod table;

use std::borrow::Cow;

pub use column::{add_check, add_column, drop_column, rename_column, retype_column};
pub use table::{create_design_index, create_table};

use crate::quote::mssql_ident;

fn quote(name: &str) -> Cow<'_, str> {
    Cow::Owned(mssql_ident(name))
}

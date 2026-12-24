//! The statements SQL Server writes differently. Every name is in brackets: T-SQL's
//! keywords are not PostgreSQL's.

mod table;

use std::borrow::Cow;

pub use table::{create_design_index, create_table};

use crate::quote::mssql_ident;

fn quote(name: &str) -> Cow<'_, str> {
    Cow::Owned(mssql_ident(name))
}

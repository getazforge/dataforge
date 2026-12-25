//! How the engine of a table tab writes names in the statements the tab builds.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::quote;

/// SQL Server's row locator, a pseudo-column: in brackets it would name a column.
pub(super) const PHYSLOC: &str = "%%physloc%%";

pub(crate) type Quote = fn(&str) -> Cow<'_, str>;

/// The rule for `engine`'s identifiers: MySQL reads a name in double quotes as a string.
pub(crate) fn quote_for(engine: Engine) -> Quote {
    match engine {
        Engine::MySql => mysql,
        Engine::SqlServer => mssql,
        _ => quote::ident,
    }
}

fn mysql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mysql_ident(name))
}

fn mssql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mssql_ident(name))
}

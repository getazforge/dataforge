//! How an engine writes names and values in the statements DataForge builds for it.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::{mongo, quote};

/// SQL Server's row locator, a pseudo-column: in brackets it would name a column.
pub(super) const PHYSLOC: &str = "%%physloc%%";

pub(crate) type Quote = fn(&str) -> Cow<'_, str>;

/// The rule for `engine`'s identifiers: MySQL reads a name in double quotes as a string.
pub(crate) fn quote_for(engine: Engine) -> Quote {
    match engine {
        Engine::MySql | Engine::MariaDb => mysql,
        Engine::SqlServer => mssql,
        _ => quote::ident,
    }
}

/// The name statements give `schema.table`; on MongoDB, the collection's expression.
pub(crate) fn qualified(engine: Engine, schema: &str, table: &str) -> String {
    if engine == Engine::MongoDb {
        return mongo::collection(schema, table);
    }
    let quote = quote_for(engine);
    format!("{}.{}", quote(schema), quote(table))
}

fn mysql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mysql_ident(name))
}

fn mssql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mssql_ident(name))
}

/// `text` as a string literal, which the server converts to its column's type.
pub(crate) fn literal(engine: Engine, text: &str) -> String {
    match engine {
        Engine::MySql | Engine::MariaDb => df_sql::ddl::mysql::literal(text),
        Engine::SqlServer => quote::mssql_literal(text),
        _ => quote::literal(text),
    }
}

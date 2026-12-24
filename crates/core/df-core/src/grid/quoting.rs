//! How the engine of a table tab writes names in the statements the tab builds.

use std::borrow::Cow;

use df_driver_api::Engine;
use df_sql::quote;

pub(crate) type Quote = fn(&str) -> Cow<'_, str>;

/// The rule for `engine`'s identifiers: MySQL reads a name in double quotes as a string.
pub(crate) fn quote_for(engine: Engine) -> Quote {
    match engine {
        Engine::MySql => mysql,
        _ => quote::ident,
    }
}

fn mysql(name: &str) -> Cow<'_, str> {
    Cow::Owned(quote::mysql_ident(name))
}

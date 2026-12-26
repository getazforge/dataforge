//! The database `show create view` runs in. The server leaves a database's name out of
//! whatever belongs to the current one, object by object, so the current database must be
//! one the view does not name. A view that reads only `information_schema` can therefore be
//! read from its own database.

use df_driver_api::DriverError;
use df_sql::quote::mysql_ident;

use crate::MySqlSession;
use crate::catalog::query;

/// Where to go from a database the view names. Every account may `use
/// information_schema`, and `view_table_usage` lists its tables like any other. The others
/// need a privilege on them: an account with rights on one database only is refused all
/// three (MySQL 8.4), although `information_schema.schemata` lists `performance_schema`.
const ELSEWHERE: [&str; 4] = ["information_schema", "performance_schema", "mysql", "sys"];

/// `ER_DBACCESS_DENIED_ERROR` and `ER_BAD_DB_ERROR`: the account may not `use` it, or the
/// server does not have it.
const CLOSED: [&str; 2] = ["1044", "1049"];

/// What a view names: its text, qualified in full, and the databases of the tables and
/// routines the server says it uses.
pub(super) struct Named {
    pub(super) definition: String,
    pub(super) used: Vec<String>,
}

impl Named {
    /// Ignores case, which at worst passes over a database that was free.
    pub(super) fn names(&self, database: &str) -> bool {
        let qualifier = format!("{}.", mysql_ident(database)).to_lowercase();
        self.definition.to_lowercase().contains(&qualifier)
            || self
                .used
                .iter()
                .any(|used| used.eq_ignore_ascii_case(database))
    }
}

/// Moves the session to a database the view does not name. `false` if there is none, and
/// the session has not moved.
pub(super) async fn leave(session: &mut MySqlSession, named: &Named) -> Result<bool, DriverError> {
    for database in ELSEWHERE.iter().filter(|database| !named.names(database)) {
        let sql = format!("use {}", mysql_ident(database));
        match query(session, &sql, &[]).await {
            Ok(_) => return Ok(true),
            Err(error) if is_closed(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn is_closed(error: &DriverError) -> bool {
    error
        .code
        .as_deref()
        .is_some_and(|code| CLOSED.contains(&code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_named_by_the_text_or_by_what_the_view_uses() {
        let named = Named {
            definition: "select `a`.`t`.`x` AS `mysql` from `a`.`t`".to_owned(),
            used: vec!["sys".to_owned()],
        };
        assert!(named.names("a"));
        assert!(named.names("A"));
        assert!(named.names("sys"));
        assert!(!named.names("mysql"));
        assert!(!named.names("t2"));
    }
}

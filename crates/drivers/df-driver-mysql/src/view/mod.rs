//! A view, read from `show create view`: `information_schema.VIEWS` has no algorithm, and
//! its copy of the query is in `utf8mb3` and drops charset introducers, so `_latin1'é'`
//! comes back as other characters and an emoji as `?`.
//!
//! The entries of [`ViewDefinition::options`] are the view's clauses, as the server writes
//! them: `algorithm` (`UNDEFINED`, `MERGE` or `TEMPTABLE`), `sql_security` (`DEFINER` or
//! `INVOKER`) and, when the view has them, `check_option` (`CASCADED` or `LOCAL`) and
//! `column_list`, the names in parentheses that the query does not carry. The definer is
//! left out, as owners are.

mod database;
mod statement;

use df_driver_api::{DriverError, ErrorKind, ViewDefinition};
use df_sql::quote::mysql_ident;
use mysql_async::prelude::Queryable;

use crate::catalog::{query, text};
use crate::{MySqlSession, describe, error, link};
use database::Named;

/// The session's current database and the view's query, if the database has the view.
const VIEW: &str = "select database(), view_definition from information_schema.views \
     where table_schema = ? and table_name = ?";

/// `ER_VIEW_INVALID`: the view reads something that is gone, or that its definer may not
/// use. `show create view` still answers with its text, and warns.
const VIEW_INVALID: u16 = 1356;

const READS: &str = "select table_schema, table_name from information_schema.view_table_usage \
     where view_schema = ? and view_name = ? \
     order by table_schema, table_name";

const CALLS: &str = "select specific_schema from information_schema.view_routine_usage \
     where table_schema = ? and table_name = ?";

pub(crate) async fn describe_view(
    session: &mut MySqlSession,
    schema: &str,
    view: &str,
) -> Result<Option<ViewDefinition>, DriverError> {
    let params = describe::params(schema, view);
    let Some(row) = query(session, VIEW, &params).await?.pop() else {
        return Ok(None);
    };
    let reads: Vec<(String, String)> = query(session, READS, &params)
        .await?
        .iter()
        .map(|row| (text(row, 0), text(row, 1)))
        .collect();
    let calls = query(session, CALLS, &params).await?;
    let named = Named {
        definition: text(&row, 1),
        used: reads
            .iter()
            .map(|(database, _)| database.clone())
            .chain(calls.iter().map(|row| text(row, 0)))
            .collect(),
    };
    let current = row.first().cloned().flatten();
    let home = current.filter(|database| named.names(database));
    let statement = show_create(session, schema, view, &named, home.as_deref()).await?;
    let created = statement::parse(&statement).ok_or_else(|| {
        unsupported(format!(
            "the view {schema}.{view} has a clause DataForge does not know"
        ))
    })?;
    Ok(Some(ViewDefinition {
        schema: schema.to_owned(),
        name: view.to_owned(),
        materialized: false,
        source: created.source,
        comment: None,
        options: created.options,
        reads,
    }))
}

/// The server's `create view` statement. `home` is the session's current database when the
/// view names it: the session leaves it for this one statement, and comes back.
async fn show_create(
    session: &mut MySqlSession,
    schema: &str,
    view: &str,
    named: &Named,
    home: Option<&str>,
) -> Result<String, DriverError> {
    let sql = format!(
        "show create view {}.{}",
        mysql_ident(schema),
        mysql_ident(view)
    );
    if home.is_some() && !database::leave(session, named).await? {
        return Err(unsupported(format!(
            "the view {schema}.{view} reads the current database and every other one \
             DataForge could read it from"
        )));
    }
    let created = query(session, &sql, &[]).await;
    // Asked before the switch back, which would clear the warnings.
    let warnings = match created {
        Ok(_) => warnings(session).await,
        Err(_) => Ok(Vec::new()),
    };
    if let Some(home) = home {
        let back = format!("use {}", mysql_ident(home));
        query(session, &back, &[]).await?;
    }
    let rows = created?;
    if is_invalid(&warnings?) {
        return Err(unsupported(format!(
            "the view {schema}.{view} reads a table, column or function that is gone, \
             or that its definer may not use"
        )));
    }
    Ok(rows.first().map(|row| text(row, 1)).unwrap_or_default())
}

/// The codes of what the server warned about the statement just run.
async fn warnings(session: &mut MySqlSession) -> Result<Vec<u16>, DriverError> {
    let (conn, link) = link::live(&mut session.conn, &session.link)?;
    if conn.get_warnings() == 0 {
        return Ok(Vec::new());
    }
    let sql = "show warnings";
    link.start_statement();
    session.sent.push(sql.to_owned());
    // As plain text: preparing a statement, as `query` does, clears the warnings.
    let rows = link
        .guard(async {
            let rows = conn.query::<(String, u16, String), _>(sql).await;
            rows.map_err(error::from_mysql)
        })
        .await?;
    Ok(rows.into_iter().map(|(_, code, _)| code).collect())
}

/// Other warnings, such as a deprecation, say nothing against the view and are dropped.
fn is_invalid(warnings: &[u16]) -> bool {
    warnings.contains(&VIEW_INVALID)
}

fn unsupported(message: String) -> DriverError {
    DriverError::new(ErrorKind::Unsupported, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_invalid_view_is_refused() {
        assert!(is_invalid(&[1287, 1356]));
        assert!(!is_invalid(&[1287, 3719]));
        assert!(!is_invalid(&[]));
    }
}

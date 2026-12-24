//! A view, read from `show create view`: `information_schema.VIEWS` has no algorithm, and
//! its copy of the query is in `utf8mb3` and drops charset introducers, so `_latin1'é'`
//! comes back as other characters and an emoji as `?`.
//!
//! The entries of [`ViewDefinition::options`] are the view's clauses, as the server writes
//! them: `algorithm` (`UNDEFINED`, `MERGE` or `TEMPTABLE`), `sql_security` (`DEFINER` or
//! `INVOKER`) and, when the view has them, `check_option` (`CASCADED` or `LOCAL`) and
//! `column_list`, the names in parentheses that the query does not carry. The definer is
//! left out, as owners are.

mod statement;

use df_driver_api::{DriverError, ErrorKind, ViewDefinition};
use df_sql::quote::mysql_ident;
use mysql_async::Conn;

use crate::MySqlSession;
use crate::catalog::{flag, query, text};
use crate::describe;

/// Whether the database has the view, and whether it is the current one.
const VIEW: &str = "select database() = table_schema from information_schema.views \
     where table_schema = ? and table_name = ?";

const READS: &str = "select table_schema, table_name from information_schema.view_table_usage \
     where view_schema = ? and view_name = ? \
     order by table_schema, table_name";

pub(crate) async fn describe_view(
    session: &mut MySqlSession,
    schema: &str,
    view: &str,
) -> Result<Option<ViewDefinition>, DriverError> {
    let params = describe::params(schema, view);
    let Some(row) = query(session, VIEW, &params).await?.pop() else {
        return Ok(None);
    };
    let statement = show_create(session, schema, view, flag(&row, 0)).await?;
    let created = statement::parse(&statement).ok_or_else(|| {
        unsupported(format!(
            "the view {schema}.{view} has a clause DataForge does not know"
        ))
    })?;
    let reads = query(session, READS, &params).await?;
    Ok(Some(ViewDefinition {
        schema: schema.to_owned(),
        name: view.to_owned(),
        materialized: false,
        source: created.source,
        comment: None,
        options: created.options,
        reads: reads
            .iter()
            .map(|row| (text(row, 0), text(row, 1)))
            .collect(),
    }))
}

/// The server's `create view` statement. It names tables without their database when the
/// view's database is the `current` one, so the session leaves it for this one statement.
async fn show_create(
    session: &mut MySqlSession,
    schema: &str,
    view: &str,
    current: bool,
) -> Result<String, DriverError> {
    let sql = format!(
        "show create view {}.{}",
        mysql_ident(schema),
        mysql_ident(view)
    );
    if current {
        query(session, "use information_schema", &[]).await?;
    }
    let created = query(session, &sql, &[]).await;
    // A view that reads something that is gone still has its text, and only a warning
    // tells. It is lost with the next statement.
    let warned = session.conn.as_ref().map_or(0, Conn::get_warnings) > 0;
    if current {
        let back = format!("use {}", mysql_ident(schema));
        query(session, &back, &[]).await?;
    }
    let rows = created?;
    if warned {
        return Err(unsupported(format!(
            "the view {schema}.{view} reads a table, column or function that is gone, \
             or that its definer may not use"
        )));
    }
    Ok(rows.first().map(|row| text(row, 1)).unwrap_or_default())
}

fn unsupported(message: String) -> DriverError {
    DriverError::new(ErrorKind::Unsupported, message)
}

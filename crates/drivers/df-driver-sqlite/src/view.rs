//! A view, read from the text SQLite keeps of the statement that created it. The one entry
//! [`ViewDefinition::options`] can have is `column_list`, the view's column names in
//! parentheses as they were written.

use df_driver_api::{DriverError, ErrorKind, ViewDefinition};
use df_sql::lexer::TokenKind;
use df_sql::refactor::sqlite_reads;
use df_sql::{Code, Dialect, quote};

use crate::SqliteSession;
use crate::catalog::{query, text};

pub(crate) async fn describe_view(
    session: &mut SqliteSession,
    schema: &str,
    view: &str,
) -> Result<Option<ViewDefinition>, DriverError> {
    // Temporary views are not listed either.
    if schema.eq_ignore_ascii_case("temp") {
        return Ok(None);
    }
    // Every table and view, with the text of the one asked for: the query may name any.
    let relations = format!(
        "select name, case when type = 'view' and name = ?1 collate nocase then sql end \
         from {}.sqlite_master where type in ('table', 'view')",
        quote::quoted_ident(schema)
    );
    let relations = query(session, &relations, &[view]).await?;
    let Some((name, statement)) = relations
        .iter()
        .find_map(|row| Some((text(row, 0), row.get(1)?.as_deref()?)))
    else {
        return Ok(None);
    };
    let unreadable = || {
        let message = format!("the statement of the view {schema}.{name} cannot be read");
        DriverError::new(ErrorKind::Unsupported, message)
    };
    let (column_list, source) = parts(statement).ok_or_else(unreadable)?;
    let (code, _) = Code::read_as(Dialect::Sqlite, source);
    let named = sqlite_reads(&code).map_err(|_| unreadable())?;
    // A view only reads its own schema. Others of its names, such as `sqlite_master` or
    // `json_each`, are not in there.
    let reads = relations
        .iter()
        .map(|row| text(row, 0))
        .filter(|relation| named.iter().any(|name| name.eq_ignore_ascii_case(relation)))
        .map(|relation| (schema.to_owned(), relation))
        .collect();
    Ok(Some(ViewDefinition {
        schema: schema.to_owned(),
        materialized: false,
        source: source.to_owned(),
        comment: None,
        options: column_list
            .map(|columns| format!("column_list={columns}"))
            .into_iter()
            .collect(),
        reads,
        name,
    }))
}

/// The column list and the query of `create view name [(columns)] as query`.
fn parts(statement: &str) -> Option<(Option<&str>, &str)> {
    let (code, _) = Code::read_as(Dialect::Sqlite, statement);
    // A reserved word: before the query it can only be a name in quotes.
    let end = (0..code.len()).find(|&at| code.is(at, "as"))?;
    let columns = (0..end)
        .find(|&at| code.kind(at) == Some(TokenKind::OpenParen))
        .map(|open| code.slice(open, code.closing(open)));
    Some((columns, statement[code.span(end).end..].trim()))
}

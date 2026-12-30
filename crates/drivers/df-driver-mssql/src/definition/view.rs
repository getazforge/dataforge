//! A view, read from the statement that created it: the catalog keeps that text whole, and
//! its query nowhere else.
//!
//! The entries of [`ViewDefinition::options`] are, in this order and when the view has
//! them, `column_list` (the names in parentheses, as written), `schemabinding=ON`,
//! `view_metadata=ON` and `check_option=ON`.

use df_driver_api::{DriverError, ErrorKind, Param, ViewDefinition};
use df_sql::lexer::TokenKind;
use df_sql::{Code, Dialect};

use crate::MssqlSession;
use crate::catalog::{cell, query, text};

const VIEW: &str = "select v.object_id, m.definition \
     from sys.views v \
     join sys.schemas s on s.schema_id = v.schema_id \
     left join sys.sql_modules m on m.object_id = v.object_id \
     where s.name = ? and v.name = ?";

/// A bound view has one row per column it reads, hence `distinct`.
const READS: &str = "select distinct s.name, o.name \
     from sys.sql_expression_dependencies d \
     join sys.objects o on o.object_id = d.referenced_id \
     join sys.schemas s on s.schema_id = o.schema_id \
     where d.referencing_id = ? and d.referencing_class = 1 and d.referenced_class = 1 \
       and o.type in ('U', 'V') \
     order by s.name, o.name";

/// `None` when there is no such view.
pub(crate) async fn view(
    session: &mut MssqlSession,
    schema: &str,
    view: &str,
) -> Result<Option<ViewDefinition>, DriverError> {
    let params = [schema, view].map(|name| Some(Param::Text(name.to_owned())));
    let Some(row) = query(session, VIEW, &params).await?.pop() else {
        return Ok(None);
    };
    // The text is also null for an account that may not see it.
    let statement = cell(&row, 1).ok_or_else(|| {
        unsupported(format!(
            "the definition of the view {schema}.{view} is encrypted, or this account may \
             not read it"
        ))
    })?;
    let created = parse(&statement).ok_or_else(|| {
        unsupported(format!(
            "the view {schema}.{view} has a definition DataForge does not understand"
        ))
    })?;
    let object = [Some(Param::Text(text(&row, 0)))];
    let reads = query(session, READS, &object)
        .await?
        .iter()
        .map(|row| (text(row, 0), text(row, 1)))
        .collect();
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

fn unsupported(message: String) -> DriverError {
    DriverError::new(ErrorKind::Unsupported, message)
}

#[derive(Debug, PartialEq, Eq)]
struct Created {
    options: Vec<String>,
    source: String,
}

/// The parts of `create view name [(columns)] [with attributes] as query
/// [with check option] [;]`. `None` for any other text.
fn parse(statement: &str) -> Option<Created> {
    let (code, balanced) = Code::read_as(Dialect::SqlServer, statement);
    if !balanced {
        return None;
    }
    let mut columns = None;
    let mut with = None;
    let mut at = (0..code.len()).find(|&i| code.is(i, "view"))? + 1;
    while !is_keyword(&code, at, "as") {
        if code.kind(at)? == TokenKind::OpenParen {
            let close = code.closing(at);
            columns = Some(code.slice(at, close));
            at = close;
        } else if is_keyword(&code, at, "with") {
            with = Some(at);
        }
        at += 1;
    }
    let has = |attribute| with.is_some_and(|with| (with..at).any(|i| code.is(i, attribute)));

    let query = at + 1;
    let mut end = code.len();
    while end > query && code.kind(end - 1) == Some(TokenKind::Semicolon) {
        end -= 1;
    }
    // All three words are reserved, so no query ends in them.
    let checked = end >= query + 3
        && code.is(end - 3, "with")
        && code.is(end - 2, "check")
        && code.is(end - 1, "option");
    if checked {
        end -= 3;
    }
    if end == query {
        return None;
    }
    // Between tokens, so that the comments around the query stay.
    let source_end = if end < code.len() {
        code.span(end).start
    } else {
        statement.len()
    };

    let mut options = Vec::new();
    options.extend(columns.map(|columns| format!("column_list={columns}")));
    for (present, option) in [
        (has("schemabinding"), "schemabinding=ON"),
        (has("view_metadata"), "view_metadata=ON"),
        (checked, "check_option=ON"),
    ] {
        if present {
            options.push(option.to_owned());
        }
    }
    Some(Created {
        options,
        source: statement[code.span(at).end..source_end].trim().to_owned(),
    })
}

/// Whether token `i` is `word` and not a piece of a name such as `v#as`: the lexer ends a
/// word at `#` and `@`, which SQL Server allows in one.
fn is_keyword(code: &Code, i: usize, word: &str) -> bool {
    let joins = |c| matches!(c, '#' | '@');
    code.is(i, word)
        && !code.sql[..code.span(i).start].ends_with(joins)
        && !code.sql[code.span(i).end..].starts_with(joins)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(statement: &str, options: &[&str], source: &str) {
        let expected = Created {
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            source: source.to_owned(),
        };
        assert_eq!(parse(statement), Some(expected), "{statement}");
    }

    #[test]
    fn reads_the_clauses_and_the_query() {
        check("create view v as select 1 as a", &[], "select 1 as a");
        check(
            "-- a view as such\nCREATE OR ALTER VIEW dbo.v (a, [b)]) WITH View_Metadata, \
             SchemaBinding AS\n select 1, 2\nWITH CHECK OPTION;\n",
            &[
                "column_list=(a, [b)])",
                "schemabinding=ON",
                "view_metadata=ON",
                "check_option=ON",
            ],
            "select 1, 2",
        );
        check("create view v as(select 1 as a);;", &[], "(select 1 as a)");
    }

    #[test]
    fn a_name_or_a_comment_cannot_end_the_header() {
        check(
            "create view [x as ]] y].[with] /* as */ -- as\n as with c as (select 1 as a) \
             select a from c",
            &[],
            "with c as (select 1 as a) select a from c",
        );
        check("create view v#as as select 1 as a", &[], "select 1 as a");
        check("create view v@with#as as select 1 a", &[], "select 1 a");
        check("create view schemabinding as select 1 a", &[], "select 1 a");
    }

    #[test]
    fn the_comments_of_the_query_stay() {
        check(
            "create view v as -- first\nselect ';' as a /* ; */ -- last\nwith check option -- c",
            &["check_option=ON"],
            "-- first\nselect ';' as a /* ; */ -- last",
        );
        check(
            "create view v as select 1 as a -- with check option;",
            &[],
            "select 1 as a -- with check option;",
        );
    }

    #[test]
    fn refuses_what_is_not_a_view() {
        for statement in [
            "",
            "create table t (a int)",
            "create view v",
            "create view v as ;",
            "create view v as with check option",
            "create view v (a as select 1",
        ] {
            assert_eq!(parse(statement), None, "{statement}");
        }
    }
}

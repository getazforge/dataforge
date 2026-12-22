use super::RefactorError;
use super::code::Code;
use super::refs::{self, Item, ItemKind, Refs};
use super::with::{self, With};
use crate::lexer::TokenKind;

/// Moves the derived table named `alias` into a common table expression of the same
/// name, after the existing ones (before the one that contains it, if one does).
pub fn extract_cte(sql: &str, alias: &str) -> Result<String, RefactorError> {
    let code = Code::parse(sql)?;
    let takes_with = [
        "select", "with", "insert", "update", "delete", "merge", "values",
    ];
    if !code.is_any(0, &takes_with) && code.kind(0) != Some(TokenKind::OpenParen) {
        return Err(RefactorError::Unsupported(
            "a statement that cannot start with `with`",
        ));
    }
    let refs = refs::scan(&code)?;
    let mut found = refs
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Subquery && i.exposed(&code).as_deref() == Some(alias));
    let (table, alias_at) = match (found.next(), found.next()) {
        (
            Some(
                item @ &Item {
                    alias: Some(at), ..
                },
            ),
            None,
        ) => (item, at),
        (Some(_), Some(_)) => return Err(RefactorError::Ambiguous(alias.to_owned())),
        _ => return Err(RefactorError::SubqueryNotFound(alias.to_owned())),
    };
    let with = with::parse(&code, 0)?;
    check_movable(&code, &refs, table, alias, with.as_ref())?;

    let alias_end = match code.kind(alias_at + 1) {
        Some(TokenKind::OpenParen) => code.closing(alias_at + 1),
        _ => alias_at,
    };
    let name = code.text(alias_at);
    let definition = format!(
        "{} as {}",
        code.slice(alias_at, alias_end),
        code.slice(table.at, table.end)
    );
    let (at, addition) = match &with {
        None => (code.span(0).start, format!("with {definition} ")),
        Some(with) => match with
            .ctes
            .iter()
            .find(|c| (c.open..c.close).contains(&table.at))
        {
            Some(around) => (code.span(around.name_at).start, format!("{definition}, ")),
            None => {
                // `with::parse` returns a clause only with at least one expression.
                let last = &with.ctes[with.ctes.len() - 1];
                (code.span(last.close).end, format!(", {definition}"))
            }
        },
    };
    let replaced = code.span(table.at).start..code.span(alias_end).end;
    Ok(code.apply(vec![(at..at, addition), (replaced, name.to_owned())]))
}

/// The query means the same at the top of the statement, and its new name hides nothing.
fn check_movable(
    code: &Code<'_>,
    refs: &Refs,
    table: &Item,
    alias: &str,
    with: Option<&With>,
) -> Result<(), RefactorError> {
    let body = table.at..table.end;
    let recursive = with.is_some_and(|w| w.recursive);
    if table.lateral {
        return Err(RefactorError::Unsupported("a `lateral` subquery"));
    }
    if refs
        .nested
        .iter()
        .any(|&(_, open)| open < table.at && table.at < code.closing(open))
    {
        return Err(RefactorError::Unsupported(
            "a subquery inside a nested `with`",
        ));
    }
    if recursive
        && with.is_some_and(|w| w.ctes.iter().any(|c| (c.open..c.close).contains(&table.at)))
    {
        return Err(RefactorError::Unsupported(
            "a subquery inside a recursive expression",
        ));
    }

    let is_alias = |name: Option<String>| name.as_deref() == Some(alias);
    let taken = with.is_some_and(|w| w.ctes.iter().any(|c| c.name == alias))
        || refs
            .nested
            .iter()
            .any(|(name, open)| name == alias && !body.contains(open))
        || refs.items.iter().any(|item| {
            matches!(item.kind, ItemKind::Table | ItemKind::Target)
                && (recursive || !body.contains(&item.at))
                && is_alias(item.table(code))
        });
    if taken {
        return Err(RefactorError::NameTaken(alias.to_owned()));
    }

    let exposed = |name: &str, inside: bool| {
        refs.items.iter().any(|item| {
            body.contains(&item.at) == inside
                && item.at != table.at
                && item.exposed(code).as_deref() == Some(name)
        })
    };
    let correlated = refs
        .qualifiers
        .iter()
        .filter(|&i| body.contains(i))
        .filter_map(|&i| code.name(i))
        .any(|name| !exposed(&name, true) && exposed(&name, false));
    if correlated {
        return Err(RefactorError::Unsupported(
            "a subquery that refers to the query around it",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{RefactorError::*, Table};
    use super::*;

    #[test]
    fn moves_the_derived_table_into_the_with_clause() {
        let cases: Table<'_> = &[
            (
                "select * from (select id from catalog.categories) sub;",
                "sub",
                Ok("with sub as (select id from catalog.categories) select * from sub;"),
            ),
            (
                "/* (x) sub */ select ') sub' from t join (select 1 a) as sub(b) on true",
                "sub",
                Ok(
                    "/* (x) sub */ with sub(b) as (select 1 a) select ') sub' from t join sub on true",
                ),
            ),
            (
                "with a as (select 1), b as (select 2) select * from a, (select * from b) sub",
                "sub",
                Ok(
                    "with a as (select 1), b as (select 2), sub as (select * from b) \
                    select * from a, sub",
                ),
            ),
            (
                "with a as (select 1), b as (select * from (select * from a) sub) table b",
                "sub",
                Ok(
                    "with a as (select 1), sub as (select * from a), b as (select * from sub) table b",
                ),
            ),
            (
                "select * from (select * from sub) sub",
                "sub",
                Ok("with sub as (select * from sub) select * from sub"),
            ),
            (
                "select * from (select 1) other",
                "sub",
                Err(SubqueryNotFound("sub".into())),
            ),
            (
                "select * from (select 1) sub union select * from (select 2) sub",
                "sub",
                Err(Ambiguous("sub".into())),
            ),
            (
                "with sub as (select 1) select * from (select 2) sub",
                "sub",
                Err(NameTaken("sub".into())),
            ),
            (
                "select * from (select 1) sub where exists (select from sub)",
                "sub",
                Err(NameTaken("sub".into())),
            ),
            (
                "select * from t, lateral (select t.a) sub",
                "sub",
                Err(Unsupported("a `lateral` subquery")),
            ),
            (
                "select * from t where exists (select * from (select t.a) sub)",
                "sub",
                Err(Unsupported("a subquery that refers to the query around it")),
            ),
        ];
        for (sql, alias, expected) in cases {
            let actual = extract_cte(sql, alias);
            assert_eq!(actual.as_deref(), expected.as_deref(), "{sql}");
        }
    }
}

use std::ops::Range;

use super::RefactorError;
use super::code::Code;
use super::refs::{self, Refs};
use super::with::{self, With};

/// Replaces the one reference to the common table expression `name` with its query as a
/// derived table, which keeps the name (or the reference's alias), and removes it from
/// the `with` clause. An expression used several times is refused: copying its query
/// would run it once for each use.
pub fn inline_cte(sql: &str, name: &str) -> Result<String, RefactorError> {
    let code = Code::parse(sql)?;
    let with = with::parse(&code, 0)?.ok_or_else(|| RefactorError::CteNotFound(name.to_owned()))?;
    let (index, cte) = with.find(name)?;
    if !code.is_any(cte.open + 1, &["select", "with", "values", "table"]) {
        return Err(RefactorError::Unsupported("inlining a data change"));
    }
    let refs = refs::scan(&code)?;
    let in_scope = |i: usize| with.recursive || i > cte.close;
    refs.check_unshadowed(&code, name, in_scope)?;
    let body = cte.open..cte.close;
    if refs.references(&code, name, |i| body.contains(&i)).count() > 0 && with.recursive {
        return Err(RefactorError::Unsupported(
            "inlining a recursive expression",
        ));
    }
    check_not_captured(&code, &with, index, &refs)?;

    let found: Vec<_> = refs.references(&code, name, in_scope).collect();
    let reference = match found.as_slice() {
        [reference] => *reference,
        [] => return Err(RefactorError::NotReferenced(name.to_owned())),
        many => {
            return Err(RefactorError::ReferencedMoreThanOnce(
                name.to_owned(),
                many.len(),
            ));
        }
    };
    if reference.at > 0 && code.is_any(reference.at - 1, &["table", "only"]) {
        return Err(RefactorError::Unsupported(
            "a reference that cannot be a derived table",
        ));
    }

    let columns = cte
        .columns
        .map_or("", |(open, close)| code.slice(open, close));
    let mut query = code.slice(cte.open, cte.close).to_owned();
    let mut edits = vec![(removal(&code, &with, index), String::new())];
    match reference.alias {
        None => {
            query.push(' ');
            query.push_str(code.text(cte.name_at));
            query.push_str(columns);
        }
        Some(alias) if !columns.is_empty() => {
            if code.kind(alias + 1) == Some(crate::lexer::TokenKind::OpenParen) {
                return Err(RefactorError::Unsupported("two column lists"));
            }
            let end = code.span(alias).end;
            edits.push((end..end, columns.to_owned()));
        }
        Some(_) => {}
    }
    edits.push((code.span(reference.at), query));
    Ok(code.apply(edits))
}

/// The query moves to where the reference is; a table it reads must not become one of
/// the expressions that are only visible there.
fn check_not_captured(
    code: &Code<'_>,
    with: &With,
    index: usize,
    refs: &Refs,
) -> Result<(), RefactorError> {
    let cte = &with.ctes[index];
    let body = cte.open..cte.close;
    let later = with.ctes[index + 1..].iter().map(|c| c.name.as_str());
    let nested = refs
        .nested
        .iter()
        .filter(|(_, open)| !body.contains(open))
        .map(|(name, _)| name.as_str());
    for other in later.chain(nested) {
        if refs.references(code, other, |i| body.contains(&i)).count() > 0 {
            return Err(RefactorError::Ambiguous(other.to_owned()));
        }
    }
    Ok(())
}

/// The bytes of the `with` clause that belong to the expression at `index`.
fn removal(code: &Code<'_>, with: &With, index: usize) -> Range<usize> {
    let cte = &with.ctes[index];
    let end = code.span(cte.close).end;
    match (index.checked_sub(1), with.ctes.get(index + 1)) {
        (Some(previous), _) => code.span(with.ctes[previous].close).end..end,
        (None, Some(next)) => code.span(cte.name_at).start..code.span(next.name_at).start,
        (None, None) => {
            let rest = code.sql[end..].trim_start();
            code.span(0).start..code.sql.len() - rest.len()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RefactorError::*, Table};
    use super::*;

    #[test]
    fn replaces_the_reference_with_a_derived_table() {
        let cases: Table<'_> = &[
            (
                "with c1 as (select id from catalog.categories) select * from c1;",
                "c1",
                Ok("select * from (select id from catalog.categories) c1;"),
            ),
            (
                "-- c1\nwith c1 as (select 'c1' a -- c1\n) select c1.a from c1 where true",
                "c1",
                Ok("-- c1\nselect c1.a from (select 'c1' a -- c1\n) c1 where true"),
            ),
            (
                "with a(x) as materialized (select 1), b as (select 2) select * from a as y, b",
                "a",
                Ok("with b as (select 2) select * from (select 1) as y(x), b"),
            ),
            (
                "with a as (select 1), \"B\" as (select * from a) select * from \"B\"",
                "B",
                Ok("with a as (select 1) select * from (select * from a) \"B\""),
            ),
            (
                "with a as (select 1), b as (select * from a) select * from b",
                "a",
                Ok("with b as (select * from (select 1) a) select * from b"),
            ),
            (
                "with c1 as (select 1) select * from c1 x, c1 y",
                "c1",
                Err(ReferencedMoreThanOnce("c1".into(), 2)),
            ),
            (
                "with c1 as (select 1) select 'from c1'",
                "c1",
                Err(NotReferenced("c1".into())),
            ),
            (
                "with c1 as (select * from t), t as (select 1) select * from c1",
                "c1",
                Err(Ambiguous("t".into())),
            ),
            (
                "with c1 as (delete from t returning *) select * from c1",
                "c1",
                Err(Unsupported("inlining a data change")),
            ),
            (
                "with c1 as (select 1) select * from c2",
                "c2",
                Err(CteNotFound("c2".into())),
            ),
        ];
        for (sql, name, expected) in cases {
            let actual = inline_cte(sql, name);
            assert_eq!(actual.as_deref(), expected.as_deref(), "{sql}");
        }
    }
}

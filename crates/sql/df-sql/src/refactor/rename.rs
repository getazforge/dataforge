use super::RefactorError;
use super::code::Code;
use super::{refs, with};
use crate::quote;

/// Renames the common table expression `name` of the statement, and every reference to
/// it, to `new_name`, quoted when PostgreSQL needs it. Both are names as the server
/// holds them, not SQL text.
pub fn rename_cte(sql: &str, name: &str, new_name: &str) -> Result<String, RefactorError> {
    if new_name.is_empty() {
        return Err(RefactorError::Unsupported("an empty name"));
    }
    let code = Code::parse(sql)?;
    let with = with::parse(&code, 0)?.ok_or_else(|| RefactorError::CteNotFound(name.to_owned()))?;
    let (_, cte) = with.find(name)?;
    let refs = refs::scan(&code)?;
    // Without `recursive`, the same name in its own query or an earlier one is a table.
    let in_scope = |i: usize| with.recursive || i > cte.close;
    refs.check_unshadowed(&code, name, in_scope)?;

    if new_name != name {
        let is_new = |other: Option<String>| other.as_deref() == Some(new_name);
        let taken = with.ctes.iter().any(|c| c.name == new_name)
            || refs.nested.iter().any(|(nested, _)| nested == new_name)
            || refs
                .items
                .iter()
                .any(|item| is_new(item.table(&code)) || is_new(item.exposed(&code)))
            || refs.qualifiers.iter().any(|&i| is_new(code.name(i)));
        if taken {
            return Err(RefactorError::NameTaken(new_name.to_owned()));
        }
    }

    let qualifiers = refs
        .qualifiers
        .iter()
        .copied()
        .filter(|&i| in_scope(i) && code.name(i).as_deref() == Some(name));
    let new_text = quote::ident(new_name);
    let edits = std::iter::once(cte.name_at)
        .chain(refs.references(&code, name, in_scope).map(|item| item.at))
        .chain(qualifiers)
        .map(|i| (code.span(i), new_text.clone().into_owned()))
        .collect();
    Ok(code.apply(edits))
}

#[cfg(test)]
mod tests {
    use super::super::{RefactorError::*, Table};
    use super::*;

    #[test]
    fn renames_every_reference_and_nothing_else() {
        let cases: Table<'_> = &[
            (
                "with sub as (select id from catalog.categories) select * from sub;",
                "in",
                Ok(r#"with "in" as (select id from catalog.categories) select * from "in";"#),
            ),
            (
                "with Sub as (select 1 a) select sub.a, \"sub\".*, 'sub' /* sub */ from SUB -- sub",
                "t",
                Ok("with t as (select 1 a) select t.a, t.*, 'sub' /* sub */ from t -- sub"),
            ),
            (
                "with sub as (select 1 a), b as (select * from sub) select * from b, sub x",
                "t",
                Ok("with t as (select 1 a), b as (select * from t) select * from b, t x"),
            ),
            (
                "with sub as (select * from sub where sub.a > 0) select * from sub",
                "t",
                Ok("with t as (select * from sub where sub.a > 0) select * from t"),
            ),
            (
                "with recursive sub as (select 1 a union all select a from sub) table sub",
                "t",
                Ok("with recursive t as (select 1 a union all select a from t) table t"),
            ),
            (
                "with sub as (select 1 d) select extract(year from sub), sub.f(), public.sub.a \
                 from sub, public.sub y where 1 is distinct from sub",
                "t",
                Ok(
                    "with t as (select 1 d) select extract(year from sub), sub.f(), public.sub.a \
                    from t, public.sub y where 1 is distinct from sub",
                ),
            ),
            ("select * from sub", "t", Err(CteNotFound("sub".into()))),
            (
                "with sub as (select 1) select * from t sub",
                "u",
                Err(Ambiguous("sub".into())),
            ),
            (
                "with sub as (select 1) select * from (with sub as (select 2) table sub) x",
                "u",
                Err(Ambiguous("sub".into())),
            ),
            (
                "with sub as (select 1) select * from sub, orders",
                "orders",
                Err(NameTaken("orders".into())),
            ),
            (
                "with sub as (select 1); select * from sub",
                "t",
                Err(NotOneStatement),
            ),
        ];
        for (sql, new_name, expected) in cases {
            let actual = rename_cte(sql, "sub", new_name);
            assert_eq!(actual.as_deref(), expected.as_deref(), "{sql}");
        }
    }
}

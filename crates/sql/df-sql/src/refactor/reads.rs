//! The relations a SQLite query names itself, not those that the views among them read.

use super::code::Code;
use super::refs::{self, ItemKind};
use super::{RefactorError, with};
use crate::lexer::TokenKind;

/// The tables and views that `code`, one SQLite query, names, in order and without their
/// schema; bare words are folded to lower case. A name may come more than once. Common
/// table expressions and table functions are left out.
pub fn sqlite_reads(code: &Code<'_>) -> Result<Vec<String>, RefactorError> {
    let refs = refs::scan(code)?;
    let outer = with::parse(code, 0)?.map_or_else(Vec::new, |with| with.ctes);
    // An expression is known in the parentheses its `with` starts, or in the whole query.
    let is_cte = |name: &str, at: usize| {
        let mut nested = refs.nested.iter();
        outer.iter().any(|cte| cte.name.eq_ignore_ascii_case(name))
            || nested.any(|(cte, open)| {
                cte.eq_ignore_ascii_case(name) && (*open..code.closing(*open)).contains(&at)
            })
    };
    let items = refs.items.iter().filter_map(|item| match item.kind {
        ItemKind::Table => Some((item.at, false)),
        ItemKind::Qualified => Some((item.at, true)),
        _ => None,
    });
    // SQLite also takes a table right after `in`.
    let operands = (0..code.len())
        .filter(|&at| code.is(at, "in"))
        .map(|at| (refs::dotted_end(code, at + 1), at + 1))
        .filter(|(end, _)| code.kind(end + 1) != Some(TokenKind::OpenParen))
        .map(|(end, start)| (end, end > start));
    let mut named: Vec<(usize, bool)> = items.chain(operands).collect();
    named.sort_unstable();
    Ok(named
        .into_iter()
        .filter_map(|(at, qualified)| Some((code.name(at)?, at, qualified)))
        .filter(|(name, at, qualified)| *qualified || !is_cte(name, *at))
        .map(|(name, ..)| name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dialect;

    #[test]
    fn names_tables_and_views_but_not_expressions_or_functions() {
        let cases = [
            ("select 1", ""),
            (
                "select * from a, [B c] x, `d` join main.\"E\" on 1",
                "a B c d E",
            ),
            (
                "select (select max(x) from a) from (select * from b) s",
                "a b",
            ),
            ("select * from (a join b using (x, y)), c", "a b c"),
            ("select x from a union select y from b order by x, y", "a b"),
            ("select a, b from t where a is distinct from b", "t"),
            (
                "with c(x) as (select x from a), d as (select * from c) select * from C, d, b",
                "a b",
            ),
            ("with c as (select * from main.c) select * from c", "c"),
            // The expression is known in its own subquery only.
            (
                "select * from (with c as (select 1 from a) select * from c) s join c",
                "a c",
            ),
            ("select * from json_each('[1]') j, a", "a"),
            (
                "select 1 from a where x in b and y not in (select z from main.d) and z in f(1)",
                "a b d",
            ),
            ("select 'from a' /* from b */ from c -- from d", "c"),
        ];
        for (sql, expected) in cases {
            let (code, _) = Code::read_as(Dialect::Sqlite, sql);
            let names = sqlite_reads(&code).expect("a readable query");
            assert_eq!(names.join(" "), expected, "{sql}");
        }
    }
}

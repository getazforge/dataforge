//! Reads a `with` clause: `[recursive] name [(columns)] as [[not] materialized] (body), ...`.

use super::RefactorError;
use super::code::Code;
use crate::Dialect;
use crate::lexer::TokenKind;

pub(super) struct With {
    pub recursive: bool,
    pub ctes: Vec<Cte>,
}

pub(super) struct Cte {
    pub name: String,
    pub name_at: usize,
    /// The parentheses of the column list.
    pub columns: Option<(usize, usize)>,
    /// The parentheses around the query.
    pub open: usize,
    pub close: usize,
}

impl With {
    /// The only expression called `name`.
    pub fn find(&self, name: &str) -> Result<(usize, &Cte), RefactorError> {
        let mut found = self.ctes.iter().enumerate().filter(|(_, c)| c.name == name);
        match (found.next(), found.next()) {
            (Some(cte), None) => Ok(cte),
            (None, _) => Err(RefactorError::CteNotFound(name.to_owned())),
            _ => Err(RefactorError::Ambiguous(name.to_owned())),
        }
    }
}

/// The clause that starts at token `at`, if that token is `with`.
pub(super) fn parse(code: &Code<'_>, at: usize) -> Result<Option<With>, RefactorError> {
    if !code.is(at, "with") {
        return Ok(None);
    }
    let recursive = code.is(at + 1, "recursive");
    let mut ctes = Vec::new();
    let end = read_list(code, at + 1 + usize::from(recursive), &mut ctes)?;
    if code.is_any(end, &["search", "cycle"]) {
        return Err(RefactorError::Unsupported("`search` and `cycle` clauses"));
    }
    Ok(Some(With { recursive, ctes }))
}

/// The names the `with` clauses of `statement`, written in `dialect`, define, those of subqueries included. It
/// reads half-typed text, keeping the names that come before what it cannot read.
pub fn cte_names(dialect: Dialect, statement: &str) -> Vec<String> {
    let (code, _) = Code::read_as(dialect, statement);
    let mut ctes = Vec::new();
    for at in (0..code.len()).filter(|&at| code.is(at, "with")) {
        let list = at + 1 + usize::from(code.is(at + 1, "recursive"));
        // An error only ends the list: `with ordinality` and `with time zone` have none.
        let _ = read_list(&code, list, &mut ctes);
    }
    ctes.into_iter().map(|cte| cte.name).collect()
}

/// Adds the expressions listed from token `i` to `ctes`; returns the token after them.
fn read_list(code: &Code<'_>, mut i: usize, ctes: &mut Vec<Cte>) -> Result<usize, RefactorError> {
    let unreadable = || RefactorError::Unsupported("a `with` clause that cannot be read");
    loop {
        let name_at = i;
        let name = code.name(i).ok_or_else(unreadable)?;
        i += 1;
        let mut columns = None;
        if code.kind(i) == Some(TokenKind::OpenParen) {
            columns = Some((i, code.closing(i)));
            i = code.closing(i) + 1;
        }
        if !code.is(i, "as") {
            return Err(unreadable());
        }
        i += 1;
        while code.is_any(i, &["not", "materialized"]) {
            i += 1;
        }
        if code.kind(i) != Some(TokenKind::OpenParen) {
            return Err(unreadable());
        }
        let close = code.closing(i);
        ctes.push(Cte {
            name,
            name_at,
            columns,
            open: i,
            close,
        });
        i = close + 1;
        if !code.is_symbol(i, ",") {
            break;
        }
        i += 1;
    }
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_expressions_of_half_typed_statements() {
        let cases = [
            (
                "with a as (select 1), \"B\" (x) as materialized (select 2) select",
                "a B",
            ),
            ("with recursive A as (select 1) select * from a join ", "a"),
            (
                "select * from (with b as (select 1) select * from b) s",
                "b",
            ),
            ("with a as (select 1), b as (select x.", "a b"),
            ("with a as (select 1)) select", "a"),
            (
                "with recursive a as (select 1) search depth first by x set o select",
                "a",
            ),
            ("select * from f() with ordinality", ""),
            ("select null::timestamp with time zone", ""),
            ("with", ""),
        ];
        for (sql, expected) in cases {
            assert_eq!(
                cte_names(Dialect::Postgres, sql).join(" "),
                expected,
                "{sql}"
            );
        }
    }
}

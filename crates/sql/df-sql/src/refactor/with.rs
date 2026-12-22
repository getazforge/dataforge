//! Reads a `with` clause: `[recursive] name [(columns)] as [[not] materialized] (body), ...`.

use super::RefactorError;
use super::code::Code;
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
    let unreadable = || RefactorError::Unsupported("a `with` clause that cannot be read");
    let recursive = code.is(at + 1, "recursive");
    let mut i = at + 1 + usize::from(recursive);
    let mut ctes = Vec::new();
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
    if code.is_any(i, &["search", "cycle"]) {
        return Err(RefactorError::Unsupported("`search` and `cycle` clauses"));
    }
    Ok(Some(With { recursive, ctes }))
}

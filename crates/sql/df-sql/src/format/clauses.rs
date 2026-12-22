//! Which words start a line: the major clauses of a query.

use super::Piece;
use crate::lexer::TokenKind;

#[derive(Default)]
pub(super) struct Clauses {
    /// One entry per open parenthesis: whether it holds a query. Elsewhere words such
    /// as `from` belong to an expression (`extract(epoch from x)`) and stay inline.
    parens: Vec<bool>,
}

impl Clauses {
    /// Follows the nesting up to `pieces[i]` and says whether it starts a clause.
    pub(super) fn track(&mut self, pieces: &[Piece], i: usize) -> bool {
        match pieces[i].kind {
            TokenKind::OpenParen => {
                let first = following(pieces, i).next();
                let is_query = first.is_some_and(|p| p.is("select") || p.is("with"));
                self.parens.push(is_query);
            }
            TokenKind::CloseParen => {
                self.parens.pop();
            }
            TokenKind::Semicolon => self.parens.clear(),
            TokenKind::Word => {
                return self.parens.last().copied().unwrap_or(true) && starts_clause(pieces, i);
            }
            _ => {}
        }
        false
    }
}

fn starts_clause(pieces: &[Piece], i: usize) -> bool {
    let word = pieces[i].text.to_ascii_lowercase();
    let previous = pieces[..i]
        .iter()
        .rev()
        .find(|p| p.kind != TokenKind::Comment);
    let after = |words: &[&str]| previous.is_some_and(|p| words.iter().any(|w| p.is(w)));
    match word.as_str() {
        "where" | "having" | "limit" => true,
        // `grant select`, `for select` and `grant insert, select` name a privilege.
        "select" => !after(&["grant", "revoke", "for", ","]),
        // `delete from` is one clause and `is distinct from` an operator.
        "from" => !after(&["delete", "distinct"]),
        "group" | "order" => following(pieces, i).next().is_some_and(|p| p.is("by")),
        "join" | "inner" | "left" | "right" | "full" | "cross" | "natural" => {
            !after(&[
                "inner", "left", "right", "full", "cross", "natural", "outer",
            ]) && (word == "join" || leads_to_join(pieces, i))
        }
        _ => false,
    }
}

/// `left outer join` is a join; `left(name, 1)` is a function call.
fn leads_to_join(pieces: &[Piece], i: usize) -> bool {
    following(pieces, i)
        .find(|p| {
            !["inner", "left", "right", "full", "outer"]
                .iter()
                .any(|w| p.is(w))
        })
        .is_some_and(|p| p.is("join"))
}

/// The tokens after `pieces[i]`, comments aside.
fn following<'p, 'a>(pieces: &'p [Piece<'a>], i: usize) -> impl Iterator<Item = &'p Piece<'a>> {
    pieces[i + 1..]
        .iter()
        .filter(|p| p.kind != TokenKind::Comment)
}

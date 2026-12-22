//! Reformats SQL in one fixed style: lower-case keywords, one space between tokens and
//! a line per major clause. Only whitespace and keyword case change, so it works on
//! half-typed text just as the lexer does.

mod clauses;
mod spacing;

#[cfg(test)]
mod tests;

use crate::keywords::is_keyword;
use crate::lexer::{TokenKind, tokenize};

/// A token that is not whitespace.
#[derive(Clone, Copy)]
struct Piece<'a> {
    kind: TokenKind,
    text: &'a str,
    /// The whitespace in front of it in the source.
    gap: &'a str,
}

impl Piece<'_> {
    fn is(&self, word: &str) -> bool {
        self.text.eq_ignore_ascii_case(word)
    }
}

/// `source` in the fixed style. Comments, strings, quoted identifiers and
/// dollar-quoted bodies are copied byte for byte.
pub fn reformat(source: &str) -> String {
    let pieces = pieces(source);
    let mut clauses = clauses::Clauses::default();
    let mut out = String::with_capacity(source.len());
    for (i, piece) in pieces.iter().enumerate() {
        let starts_clause = clauses.track(&pieces, i);
        out.push_str(spacing::before(&pieces, i, starts_clause));
        if piece.kind == TokenKind::Word && is_keyword(piece.text) {
            out.push_str(&piece.text.to_ascii_lowercase());
        } else {
            out.push_str(piece.text);
        }
    }
    out
}

fn pieces(source: &str) -> Vec<Piece<'_>> {
    let mut gap = "";
    let mut pieces = Vec::new();
    for token in tokenize(source) {
        let text = &source[token.span];
        if token.kind == TokenKind::Whitespace {
            gap = text;
        } else {
            pieces.push(Piece {
                kind: token.kind,
                text,
                gap,
            });
            gap = "";
        }
    }
    pieces
}

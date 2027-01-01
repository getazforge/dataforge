//! Reformats SQL: one space between tokens, a line per major clause, and the rest as a
//! [`Style`] says. Only whitespace and keyword case change, so it works on half-typed text
//! just as the lexer does.

mod clauses;
mod spacing;
mod style;

#[cfg(test)]
mod tests;

use std::borrow::Cow;

use crate::Dialect;
use crate::keywords::{is_keyword, is_plain_keyword};
use crate::lexer::{TokenKind, tokenize_as};
use clauses::Clauses;
use spacing::Separator;
pub use style::{ColumnBreaks, KeywordCase, Style};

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

/// `source` in `style`, read as `dialect`. Comments, strings, quoted identifiers and
/// dollar-quoted bodies are copied byte for byte.
pub fn reformat(dialect: Dialect, source: &str, style: &Style) -> String {
    let pieces = pieces(dialect, source);
    let mut clauses = Clauses::new(style);
    let mut out = String::with_capacity(source.len());
    let (blank, width) = match style.indent_with_tabs {
        true => ('\t', 1),
        false => (' ', style.indent),
    };
    for (i, piece) in pieces.iter().enumerate() {
        let place = clauses.track(&pieces, i);
        let separator = spacing::before(&pieces, i, place);
        match separator {
            Separator::Nothing | Separator::LineStarted => {}
            Separator::Space => out.push(' '),
            Separator::Line => out.push('\n'),
        }
        if matches!(separator, Separator::Line | Separator::LineStarted) {
            out.extend(std::iter::repeat_n(blank, place.level * width));
        }
        out.push_str(&written(dialect, piece, style.keyword_case));
    }
    out
}

/// The piece with its keyword in `case`. Only PostgreSQL folds every name, so in the
/// other dialects a word that may be one stays as it was written.
fn written<'a>(dialect: Dialect, piece: &Piece<'a>, case: KeywordCase) -> Cow<'a, str> {
    let text = piece.text;
    let lowers =
        || is_plain_keyword(dialect, text) || dialect == Dialect::Postgres && is_keyword(text);
    match case {
        _ if piece.kind != TokenKind::Word => text.into(),
        KeywordCase::Lower if lowers() => text.to_ascii_lowercase().into(),
        KeywordCase::Upper if is_plain_keyword(dialect, text) => text.to_ascii_uppercase().into(),
        _ => text.into(),
    }
}

fn pieces(dialect: Dialect, source: &str) -> Vec<Piece<'_>> {
    let mut gap = "";
    let mut pieces: Vec<Piece> = Vec::new();
    // Where the variable or temporary name being read starts, once its first sign is.
    let mut name_start = None;
    for token in tokenize_as(dialect, source) {
        let text = token.text(source);
        if token.kind == TokenKind::Whitespace {
            gap = text;
            name_start = None;
            continue;
        }
        let signs = starts_name(dialect, text);
        let named = matches!(
            token.kind,
            TokenKind::Word | TokenKind::QuotedIdent | TokenKind::String | TokenKind::Number
        );
        match (name_start, pieces.last_mut()) {
            (Some(start), Some(sign)) if signs || named => {
                sign.text = &source[start..token.span.end];
                if named {
                    sign.kind = TokenKind::Word;
                }
            }
            _ => pieces.push(Piece {
                kind: token.kind,
                text,
                gap,
            }),
        }
        name_start = signs.then(|| name_start.unwrap_or(token.span.start));
        gap = "";
    }
    pieces
}

/// Whether `text` is a sign that begins a name, and means something else apart from it:
/// `@x`, `@@version`, `#temporary`, `?1`. In PostgreSQL they are operators.
fn starts_name(dialect: Dialect, text: &str) -> bool {
    match dialect {
        Dialect::Postgres => false,
        Dialect::MySql => text == "@",
        Dialect::Sqlite => matches!(text, "@" | "?"),
        Dialect::SqlServer => matches!(text, "@" | "#"),
    }
}

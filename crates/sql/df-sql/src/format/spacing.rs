//! What goes between two tokens. Some tokens mean something else once separated (the
//! lexer emits one symbol per character), so those stay as close as they were written.

use super::Piece;
use super::clauses::Place;
use crate::keywords::is_keyword;
use crate::lexer::TokenKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Separator {
    Nothing,
    Space,
    Line,
    /// Nothing but the indentation: a line comment brings its own line break.
    LineStarted,
}

/// The separator in front of `pieces[i]`, which goes to `place`.
pub(super) fn before(pieces: &[Piece], i: usize, place: Place) -> Separator {
    let Some(previous) = i.checked_sub(1).map(|p| &pieces[p]) else {
        return Separator::Nothing;
    };
    let next = &pieces[i];
    if previous.kind == TokenKind::Comment && previous.text.ends_with('\n') {
        return Separator::LineStarted;
    }
    // Comments stay on their line, and `'a' 'b'` only concatenates across lines.
    let keeps_lines = previous.kind == TokenKind::Comment
        || next.kind == TokenKind::Comment
        || (previous.kind == TokenKind::String && next.kind == TokenKind::String);
    if keeps_lines && next.gap.contains('\n') {
        return Separator::Line;
    }
    if previous.kind == TokenKind::Semicolon && next.kind != TokenKind::Comment {
        return Separator::Line;
    }
    if next.text == "," && place.breaks {
        return Separator::Line;
    }
    if matches!(next.kind, TokenKind::Semicolon | TokenKind::CloseParen)
        || next.text == ","
        || previous.kind == TokenKind::OpenParen
        || (next.gap.is_empty() && is_glued(pieces, i))
    {
        return Separator::Nothing;
    }
    if place.breaks {
        Separator::Line
    } else {
        Separator::Space
    }
}

/// Whether `pieces[i]`, written right after the token before it, must stay there.
fn is_glued(pieces: &[Piece], i: usize) -> bool {
    let (previous, next) = (&pieces[i - 1], &pieces[i]);
    let earlier = i.checked_sub(2).map(|p| &pieces[p]);
    // Member access, casts, `:name`, subscripts and a half-typed `$tag`.
    if matches!(previous.text, "." | ":" | "[" | "$") {
        return true;
    }
    if matches!(next.text, "." | ":" | "[" | "]" | "(") {
        return !is_operator(previous) && previous.text != ",";
    }
    // The host of a MySQL account: `'ann'@'localhost'`.
    if next.text.len() > 1 && next.text.starts_with('@') {
        return !is_operator(previous) && previous.text != ",";
    }
    match (previous.kind, next.kind) {
        // `B'1'`, `X'ff'`, `N'a'`.
        (TokenKind::Word, TokenKind::String) => true,
        // `U&'..'` and `U&".."`.
        (TokenKind::Word, _) if next.text == "&" => {
            previous.is("u")
                && pieces.get(i + 1).is_some_and(|p| {
                    p.gap.is_empty() && matches!(p.kind, TokenKind::String | TokenKind::QuotedIdent)
                })
        }
        (_, TokenKind::String | TokenKind::QuotedIdent) if previous.text == "&" => {
            earlier.is_some_and(|p| p.is("u") && previous.gap.is_empty())
        }
        // `1e-5` reaches us as three tokens.
        (TokenKind::Number, _) if is_sign(next) => previous.text.ends_with(['e', 'E']),
        _ if is_operator(previous) && is_operator(next) => !starts_signed_value(pieces, i),
        _ if is_sign(previous) => is_unary(pieces, i - 1),
        _ => false,
    }
}

/// PostgreSQL reads `=-1` as `=` and `-1`: an operator only ends in `+` or `-` when it
/// has one of ``~!@#%^&|`?``.
fn starts_signed_value(pieces: &[Piece], i: usize) -> bool {
    let ends_operator = pieces
        .get(i + 1)
        .is_none_or(|p| !p.gap.is_empty() || !is_operator(p));
    let may_end_in_sign = pieces[..i]
        .iter()
        .enumerate()
        .rev()
        .take_while(|(j, p)| is_operator(p) && pieces[j + 1].gap.is_empty())
        .any(|(_, p)| {
            p.text
                .contains(['~', '!', '@', '#', '%', '^', '&', '|', '`', '?'])
        });
    is_sign(&pieces[i]) && ends_operator && !may_end_in_sign
}

/// Whether the sign at `pieces[i]` applies to the value after it alone.
fn is_unary(pieces: &[Piece], i: usize) -> bool {
    let Some(previous) = i.checked_sub(1).map(|p| &pieces[p]) else {
        return true;
    };
    let exponent = previous.kind == TokenKind::Number
        && previous.text.ends_with(['e', 'E'])
        && pieces[i].gap.is_empty();
    // In `@-1` the sign is the end of the operator `@-`.
    let ends_operator_name =
        is_operator(previous) && pieces[i].gap.is_empty() && !starts_signed_value(pieces, i);
    if ends_operator_name {
        return false;
    }
    exponent
        || is_operator(previous)
        || previous.kind == TokenKind::OpenParen
        || matches!(previous.text, "," | "[")
        // `then -1` is a sign; `current_date-1` is a subtraction.
        || (previous.kind == TokenKind::Word
            && is_keyword(previous.text)
            && !pieces[i].gap.is_empty())
}

fn is_sign(piece: &Piece) -> bool {
    matches!(piece.text, "+" | "-")
}

/// A character PostgreSQL builds operators from.
fn is_operator(piece: &Piece) -> bool {
    piece.kind == TokenKind::Symbol
        && piece.text.contains([
            '+', '-', '*', '/', '<', '>', '=', '~', '!', '@', '#', '%', '^', '&', '|', '`', '?',
        ])
}

//! Reads back the column lists of the keys, foreign keys and index elements a server
//! prints. Names come out unquoted, as the catalog stores them.

use super::key::ReferentialAction;
use crate::keywords::is_plain_keyword;
use crate::lexer::{Token, TokenKind, tokenize_as};
use crate::quote::unquote_ident;
use crate::{Code, Dialect};

/// The columns a printed key, foreign key or index names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listed {
    /// Empty when one of them is no plain column, such as an expression.
    pub columns: Vec<String>,
    /// Of a foreign key, paired with `columns` by position.
    pub referenced_columns: Vec<String>,
    pub on_delete: Option<ReferentialAction>,
    pub on_update: Option<ReferentialAction>,
    /// Nothing is said besides the columns and the actions, so writing them again loses nothing.
    pub plain: bool,
}

/// Reads `definition`: a constraint without its name, such as `UNIQUE (a, b)`, or the
/// elements of an index, `(a, b)`.
pub fn listed(dialect: Dialect, definition: &str) -> Listed {
    let mut tokens = tokenize_as(dialect, definition);
    tokens.retain(|token| !token.kind.is_trivia());
    let Some(open) = tokens.iter().position(|t| t.kind == TokenKind::OpenParen) else {
        return Listed::default();
    };
    // SQL Server says how a key is stored; the other way round than usual is kept.
    let words: Vec<String> = tokens[..open]
        .iter()
        .map(|token| token.text(definition).to_ascii_uppercase())
        .collect();
    let has = |word: &str| words.iter().any(|of| of == word);
    let unusual = has("PRIMARY") && has("NONCLUSTERED")
        || has("UNIQUE") && words.last().is_some_and(|word| word == "CLUSTERED");

    let Some((columns, mut rest)) = list(&tokens[open..], definition) else {
        return Listed::default();
    };
    let mut referenced_columns = Vec::new();
    let references = rest
        .first()
        .is_some_and(|token| token.text(definition).eq_ignore_ascii_case("references"));
    if references {
        let open = rest.iter().position(|t| t.kind == TokenKind::OpenParen);
        match open.and_then(|open| list(&rest[open..], definition)) {
            Some((found, after)) => (referenced_columns, rest) = (found, after),
            None => return Listed::default(),
        }
    }
    let (mut on_delete, mut on_update) = (None, None);
    while references && let Some((event, action, after)) = action(rest, definition) {
        match event {
            Event::Delete => on_delete = Some(action),
            Event::Update => on_update = Some(action),
        }
        rest = after;
    }
    Listed {
        columns,
        referenced_columns,
        on_delete,
        on_update,
        plain: rest.is_empty() && !unusual,
    }
}

#[derive(Clone, Copy)]
enum Event {
    Delete,
    Update,
}

/// The `on delete` or `on update` that `tokens` start with, and what follows it.
fn action<'t>(tokens: &'t [Token], sql: &str) -> Option<(Event, ReferentialAction, &'t [Token])> {
    let is = |token: &Token, word: &str| token.text(sql).eq_ignore_ascii_case(word);
    let [on, event, rest @ ..] = tokens else {
        return None;
    };
    let event = match (is(event, "delete"), is(event, "update")) {
        (true, _) if is(on, "on") => Event::Delete,
        (_, true) if is(on, "on") => Event::Update,
        _ => return None,
    };
    ReferentialAction::ALL.into_iter().find_map(|action| {
        let words: Vec<&str> = action.sql().split(' ').collect();
        let (said, after) = rest.split_at_checked(words.len())?;
        let same = said.iter().zip(words).all(|(token, word)| is(token, word));
        same.then_some((event, action, after))
    })
}

/// The names of the parenthesised list `tokens` start with, and what follows it. `None`
/// unless every entry is a name alone.
fn list<'t>(tokens: &'t [Token], sql: &str) -> Option<(Vec<String>, &'t [Token])> {
    let mut names = Vec::new();
    let mut at = 1;
    loop {
        let token = tokens.get(at)?;
        names.push(match token.kind {
            TokenKind::Word => token.text(sql).to_owned(),
            TokenKind::QuotedIdent => unquote_ident(token.text(sql))?,
            _ => return None,
        });
        match tokens.get(at + 1)?.kind {
            TokenKind::CloseParen => return Some((names, &tokens[at + 2..])),
            TokenKind::Symbol if tokens[at + 1].text(sql) == "," => at += 2,
            _ => return None,
        }
    }
}

/// Whether the index elements a server prints, `(lower(a)) WHERE (b > 0)`, use `column`,
/// in an expression too. A function, type or collation of its name is not the column.
pub fn mentions(dialect: Dialect, elements: &str, column: &str) -> bool {
    let (code, _) = Code::read_as(dialect, elements);
    (0..code.len()).any(|at| {
        let named = code.identifier(at).is_some_and(|name| match dialect {
            Dialect::Postgres => name == column,
            _ => name.eq_ignore_ascii_case(column),
        });
        named && is_column(dialect, &code, at)
    })
}

/// Whether the name at `at` stands where a column does.
fn is_column(dialect: Dialect, code: &Code<'_>, at: usize) -> bool {
    // Before the first token there is none, and `code` answers so.
    let before = |count: usize| at.wrapping_sub(count);
    let typed = code.is_symbol(before(1), ":") && code.is_symbol(before(2), ":")
        || code.is_any(before(1), &["as", "collate"]);
    let qualified = code.is_symbol(before(1), ".") || code.is_symbol(at + 1, ".");
    // MySQL writes the length of a prefix after the column: `a`(10).
    let called = dialect != Dialect::MySql && code.kind(at + 1) == Some(TokenKind::OpenParen);
    // `extract(year from a)`
    let unit = code.is(before(2), "extract") && code.is(at + 1, "from");
    if typed || qualified || called || unit {
        return false;
    }
    if code.kind(at) != Some(TokenKind::Word) {
        return true;
    }
    if in_cast_type(code, at) || in_phrase(code, at) {
        return false;
    }
    match dialect {
        // They print every column in quotes.
        Dialect::MySql | Dialect::SqlServer => false,
        // `desc` or `key` can be a column without quotes, but only where a value starts.
        Dialect::Postgres | Dialect::Sqlite => {
            !is_plain_keyword(dialect, code.text(at))
                || matches!(
                    code.kind(before(1)),
                    Some(TokenKind::OpenParen | TokenKind::Symbol)
                )
                || code.is_any(before(1), &["where", "and", "or", "not"])
        }
    }
}

/// Whether only bare words stand between an `as` and the one at `at`, as in
/// `cast(x as unsigned big int)`: SQLite takes any words as a type.
fn in_cast_type(code: &Code<'_>, at: usize) -> bool {
    (0..at)
        .rev()
        .take_while(|&i| code.kind(i) == Some(TokenKind::Word))
        .any(|i| code.is(i, "as"))
}

/// Whether the bare word at `at` is part of a type or phrase of several words, such as
/// `timestamp with time zone`, that [`is_plain_keyword`] does not know.
fn in_phrase(code: &Code<'_>, at: usize) -> bool {
    const FIELDS: &[&str] = &["year", "month", "day", "hour", "minute", "second"];
    let follows = |words: &[&str]| code.is_any(at.wrapping_sub(1), words);
    match code.text(at).to_ascii_lowercase().as_str() {
        "at" | "without" => code.is(at + 1, "time"),
        "time" => follows(&["at", "with", "without"]),
        "zone" => follows(&["time"]),
        "precision" => follows(&["double"]),
        "varying" => follows(&["character", "char", "bit"]),
        "to" => follows(FIELDS),
        field => FIELDS.contains(&field) && follows(&["interval", "to"]),
    }
}

/// The condition of a printed check, such as `n > 0` of `CHECK ((n > 0))`; `None` when
/// the definition is no plain check.
pub fn check_condition(dialect: Dialect, definition: &str) -> Option<&str> {
    let mut tokens = tokenize_as(dialect, definition);
    tokens.retain(|token| !token.kind.is_trivia());
    let [first, rest @ ..] = tokens.as_slice() else {
        return None;
    };
    if !first.text(definition).eq_ignore_ascii_case("check") || closing(rest)? != rest.len() - 1 {
        return None;
    }
    let mut inner = &rest[1..rest.len() - 1];
    // PostgreSQL and SQL Server wrap the condition once more.
    if closing(inner) == inner.len().checked_sub(1) {
        inner = &inner[1..inner.len() - 1];
    }
    Some(&definition[inner.first()?.span.start..inner.last()?.span.end])
}

/// Where the `(` that `tokens` start with closes.
fn closing(tokens: &[Token]) -> Option<usize> {
    if tokens.first()?.kind != TokenKind::OpenParen {
        return None;
    }
    let mut depth = 0;
    tokens.iter().position(|token| {
        match token.kind {
            TokenKind::OpenParen => depth += 1,
            TokenKind::CloseParen => depth -= 1,
            _ => {}
        }
        depth == 0
    })
}

#[cfg(test)]
mod tests;

//! The names of the objects a statement is about.

use crate::lexer::TokenKind;
use crate::refactor::code::Code;

/// The names from token `i` on, up to the first token that does not continue the list.
pub(super) fn list(code: &Code<'_>, mut i: usize) -> Vec<Vec<String>> {
    let mut names = Vec::new();
    loop {
        i += usize::from(code.is(i, "only"));
        let Some((name, after)) = qualified(code, i) else {
            return names;
        };
        names.push(name);
        // PostgreSQL's `*` includes the tables that inherit.
        i = after + usize::from(code.is_symbol(after, "*"));
        if !code.is_symbol(i, ",") {
            return names;
        }
        i += 1;
    }
}

/// The table an update or a delete names, `i` being the token after its verb.
pub(super) fn target(code: &Code<'_>, mut i: usize) -> Option<Vec<String>> {
    const MODIFIERS: [&str; 5] = ["low_priority", "quick", "ignore", "from", "only"];
    loop {
        if code.is_any(i, &MODIFIERS) {
            i += 1;
        } else if code.is(i, "or") {
            // SQLite's `or replace`.
            i += 2;
        } else if code.is(i, "top") {
            i = match code.kind(i + 1) {
                Some(TokenKind::OpenParen) => code.closing(i + 1) + 1,
                _ => i + 2,
            };
            i += usize::from(code.is(i, "percent"));
        } else {
            break;
        }
    }
    // `only (t)`
    i += usize::from(code.kind(i) == Some(TokenKind::OpenParen));
    qualified(code, i).map(|(name, _)| name)
}

/// The table that `path` is the alias of in the tables listed in `level`.
pub(super) fn aliased(code: &Code<'_>, level: &[usize], path: &[String]) -> Option<Vec<String>> {
    let [alias] = path else {
        return None;
    };
    level.iter().find_map(|&i| {
        if !code.is_any(i, &["from", "join"]) && !code.is_symbol(i, ",") {
            return None;
        }
        let (name, after) = qualified(code, i + 1)?;
        let after = after + usize::from(code.is(after, "as"));
        let found = code.identifier(after)?;
        found.eq_ignore_ascii_case(alias).then_some(name)
    })
}

/// The name at token `i`, with those that qualify it, and the token after it.
fn qualified(code: &Code<'_>, mut i: usize) -> Option<(Vec<String>, usize)> {
    let mut path = Vec::new();
    loop {
        // SQL Server's `#temporary` tables and `@table` variables.
        let mut part = String::new();
        while code.is_symbol(i, "#") || code.is_symbol(i, "@") {
            part.push_str(code.text(i));
            i += 1;
        }
        if let Some(name) = code.identifier(i) {
            part.push_str(&name);
            path.push(part);
            i += 1;
        }
        // The schema may be left out: `shop..person`.
        if !code.is_symbol(i, ".") {
            break;
        }
        i += 1;
    }
    (!path.is_empty()).then_some((path, i))
}

//! Moving SQL the server printed from one schema to another.

use crate::lexer::{Token, TokenKind, tokenize};
use crate::quote::{ident, literal};

/// `sql` with every `from.` qualifier naming `to` instead, including the one inside a
/// `'...'::regclass` literal. Other strings, comments and bare names stay as they are.
pub fn requalify(sql: &str, from: &str, to: &str) -> String {
    let tokens = tokenize(sql);
    let text = |index: usize| tokens.get(index).map(|token: &Token| token.text(sql));
    let mut out = String::with_capacity(sql.len());
    for (index, token) in tokens.iter().enumerate() {
        let found = token.text(sql);
        let qualifies =
            text(index + 1) == Some(".") && (index == 0 || text(index - 1) != Some("."));
        let names_from = match token.kind {
            TokenKind::Word => found == from,
            TokenKind::QuotedIdent => unquoted(found, '"').is_some_and(|name| name == from),
            _ => false,
        };
        let regclass = token.kind == TokenKind::String
            && text(index + 1) == Some(":")
            && text(index + 2) == Some(":")
            && text(index + 3) == Some("regclass");
        if qualifies && names_from {
            out.push_str(&ident(to));
        } else if let Some(name) = regclass.then(|| unquoted(found, '\'')).flatten() {
            out.push_str(&literal(&requalify(&name, from, to)));
        } else {
            out.push_str(found);
        }
    }
    out
}

fn unquoted(text: &str, quote: char) -> Option<String> {
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    Some(inner.replace(&format!("{quote}{quote}"), &quote.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_the_schema_qualifier_only() {
        let cases = [
            ("a.t", "b.t"),
            (
                "CREATE INDEX a ON a.t USING btree (a)",
                "CREATE INDEX a ON b.t USING btree (a)",
            ),
            ("'x'::a.color[]", "'x'::b.color[]"),
            ("nextval('a.s'::regclass)", "nextval('b.s'::regclass)"),
            ("a.f('a.s')", "b.f('a.s')"),
            ("x.a.y + ab.t -- a.t", "x.a.y + ab.t -- a.t"),
            ("\"a\".t", "b.t"),
        ];
        for (sql, expected) in cases {
            assert_eq!(requalify(sql, "a", "b"), expected, "{sql}");
        }
        assert_eq!(requalify("\"A b\".t", "A b", "C d"), "\"C d\".t");
    }
}

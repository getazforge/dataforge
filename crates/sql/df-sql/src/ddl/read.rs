//! Reads back the column lists of the keys, foreign keys and index elements a server
//! prints. Names come out unquoted, as the catalog stores them.

use crate::Dialect;
use crate::lexer::{Token, TokenKind, tokenize_as};
use crate::quote::unquote_ident;

/// The columns a printed key, foreign key or index names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listed {
    /// Empty when one of them is no plain column, such as an expression.
    pub columns: Vec<String>,
    /// Of a foreign key, paired with `columns` by position.
    pub referenced_columns: Vec<String>,
    /// Nothing is said besides the columns, so writing them again loses nothing.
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
    Listed {
        columns,
        referenced_columns,
        plain: rest.is_empty() && !unusual,
    }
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
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn reads_the_columns_of_each_engine_s_keys() {
        type Names<'a> = &'a [&'a str];
        let cases: [(Dialect, &str, Names, Names, bool); 7] = [
            (Dialect::Postgres, "PRIMARY KEY (id)", &["id"], &[], true),
            (
                Dialect::Postgres,
                "FOREIGN KEY (a, \"B\") REFERENCES s.t(x, y)",
                &["a", "B"],
                &["x", "y"],
                true,
            ),
            (
                Dialect::MySql,
                "FOREIGN KEY (`a`) REFERENCES `s`.`t` (`id`) ON DELETE CASCADE",
                &["a"],
                &["id"],
                false,
            ),
            (
                Dialect::SqlServer,
                "PRIMARY KEY CLUSTERED ([a]]b])",
                &["a]b"],
                &[],
                true,
            ),
            (
                Dialect::SqlServer,
                "UNIQUE CLUSTERED ([a])",
                &["a"],
                &[],
                false,
            ),
            (Dialect::Postgres, "(a) WHERE (a > 0)", &["a"], &[], false),
            (Dialect::Postgres, "(lower(a))", &[], &[], false),
        ];
        for (dialect, definition, columns, referenced, plain) in cases {
            let expected = Listed {
                columns: names(columns),
                referenced_columns: names(referenced),
                plain,
            };
            assert_eq!(listed(dialect, definition), expected, "{definition}");
        }
    }

    #[test]
    fn reads_a_check_s_condition() {
        let cases = [
            (Dialect::Postgres, "CHECK ((n > 0))", Some("n > 0")),
            (
                Dialect::MySql,
                "CHECK ((`a` > 0) and (`b` > 0))",
                Some("(`a` > 0) and (`b` > 0)"),
            ),
            (Dialect::SqlServer, "CHECK ([n]>(0))", Some("[n]>(0)")),
            (Dialect::Postgres, "CHECK ((n > 0)) NOT VALID", None),
            (Dialect::Postgres, "EXCLUDE USING gist (a WITH =)", None),
        ];
        for (dialect, definition, condition) in cases {
            assert_eq!(check_condition(dialect, definition), condition);
        }
    }
}

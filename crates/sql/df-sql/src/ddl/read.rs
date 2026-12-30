//! Reads back the column lists of the keys, foreign keys and index elements a server
//! prints. Names come out unquoted, as the catalog stores them.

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
    fn finds_the_columns_an_index_uses() {
        let cases = [
            (Dialect::Postgres, "(lower(name))", "name", true),
            (Dialect::Postgres, "(lower(name))", "lower", false),
            (Dialect::Postgres, "(\"left\"(name, 1))", "left", false),
            (Dialect::Postgres, "(((a || 'name'::text)))", "name", false),
            (Dialect::Postgres, "(((a)::text))", "text", false),
            (Dialect::Postgres, "(a COLLATE \"C\")", "C", false),
            (Dialect::Postgres, "(lower(\"Name\"))", "Name", true),
            (Dialect::Postgres, "(lower(\"Name\"))", "name", false),
            (Dialect::Postgres, "(EXTRACT(year FROM d))", "year", false),
            (Dialect::Postgres, "(EXTRACT(year FROM d))", "d", true),
            (Dialect::Postgres, "(lower(key) DESC)", "key", true),
            (Dialect::Postgres, "(a) INCLUDE (b)", "b", true),
            (Dialect::Postgres, "(a) WHERE (b > 0)", "b", true),
            (Dialect::MySql, "((lower(`name`)))", "name", true),
            (Dialect::MySql, "((cast(`a` as char(9))))", "char", false),
            (Dialect::MySql, "(`a`(10), `b`)", "a", true),
            (Dialect::SqlServer, "([a]) WHERE ([b]>(0))", "b", true),
            (Dialect::Sqlite, "(Lower(NAME) desc)", "name", true),
            (Dialect::Sqlite, "(lower(a) desc)", "desc", false),
            (Dialect::Sqlite, "(lower(a), desc)", "desc", true),
            (Dialect::Sqlite, "(a) where key is not null", "key", true),
            (Dialect::Sqlite, "(cast(a as text))", "text", false),
        ];
        for (dialect, elements, column, expected) in cases {
            let found = mentions(dialect, elements, column);
            assert_eq!(found, expected, "{column} in {elements}");
        }
    }

    #[test]
    fn a_word_of_a_type_or_phrase_is_no_column() {
        let postgres = [
            ("(((x)::timestamp with time zone))", "zone", false),
            ("(((x)::timestamp with time zone))", "time", false),
            ("(((x)::time(3) without time zone))", "without", false),
            ("((x AT TIME ZONE 'UTC'::text))", "zone", false),
            ("((x at time zone 'UTC'::text))", "zone", false),
            ("((x at time zone 'UTC'::text))", "time", false),
            ("((x at time zone 'UTC'::text))", "at", false),
            ("((x AT TIME ZONE zone))", "zone", true),
            ("((at AT TIME ZONE 'UTC'::text))", "at", true),
            ("(((x)::double precision))", "precision", false),
            ("(((x)::character varying))", "varying", false),
            ("(((x)::bit varying(3)))", "varying", false),
            ("(((x)::interval day to second))", "day", false),
            ("(((x)::interval day to second))", "to", false),
            ("(((x)::interval day to second))", "second", false),
            ("(((day)::interval day to second))", "day", true),
            ("(zone)", "zone", true),
            ("(lower(zone))", "zone", true),
            ("(a, zone DESC)", "zone", true),
            ("(a) WHERE (zone > 0)", "zone", true),
            ("(a) WHERE zone > 0", "zone", true),
            ("(\"zone\")", "zone", true),
            ("(varying, \"precision\", \"time\")", "varying", true),
            ("(varying, \"precision\", \"time\")", "precision", true),
            ("(varying, \"precision\", \"time\")", "time", true),
            (
                "((CASE WHEN (a > 0) THEN second ELSE day END))",
                "day",
                true,
            ),
        ]
        .map(|(elements, column, expected)| (Dialect::Postgres, elements, column, expected));
        let others = [
            (
                Dialect::MySql,
                "((cast(`x` as double precision)))",
                "precision",
                false,
            ),
            (
                Dialect::MySql,
                "((cast(`precision` as double precision)))",
                "precision",
                true,
            ),
            (
                Dialect::Sqlite,
                "(cast(x as double precision))",
                "precision",
                false,
            ),
            (
                Dialect::Sqlite,
                "(cast(x as char varying))",
                "varying",
                false,
            ),
            (
                Dialect::Sqlite,
                "(cast(varying as char varying))",
                "varying",
                true,
            ),
        ];
        // SQLite takes any words as the name of a type.
        let casts = [
            ("(cast(x as unsigned big int))", "unsigned", false),
            ("(cast(x as unsigned big int))", "big", false),
            ("(cast(x as unsigned big int))", "int", false),
            ("(cast(x as unsigned big int))", "x", true),
            ("(cast(x as varchar(10)))", "varchar", false),
            ("(cast(x as decimal(10, 2)))", "decimal", false),
            ("(cast(big as int))", "big", true),
            ("(lower(int) || cast(x as text))", "int", true),
            ("(cast(x as int), big)", "big", true),
        ]
        .map(|(elements, column, expected)| (Dialect::Sqlite, elements, column, expected));
        let cases = postgres.into_iter().chain(others).chain(casts);
        for (dialect, elements, column, expected) in cases {
            let found = mentions(dialect, elements, column);
            assert_eq!(found, expected, "{dialect}: {column} in {elements}");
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

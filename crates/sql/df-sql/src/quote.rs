//! Quoting of identifiers and literals: PostgreSQL's unless a function names another
//! engine. Every SQL text DataForge builds goes through these functions.

mod keywords;
mod mssql;
mod mysql;

use std::borrow::Cow;

use crate::Dialect;
use crate::keywords::is_plain_keyword;
use keywords::KEYWORDS_NEEDING_QUOTES;

/// Quotes `name` only when PostgreSQL needs it, like the server's `quote_ident()`,
/// so generated SQL stays as readable as what a person would type.
pub fn ident(name: &str) -> Cow<'_, str> {
    if is_plain_identifier(name) && !is_keyword(name) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(quoted_ident(name))
    }
}

/// `name` as a MySQL identifier. Always quoted: MySQL's keywords are not PostgreSQL's.
pub fn mysql_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// `name` as a SQL Server identifier, in brackets. Always quoted: T-SQL's keywords are
/// not PostgreSQL's.
pub fn mssql_ident(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// `name` in quotes whether or not PostgreSQL needs them, for a server whose keywords
/// are not PostgreSQL's.
pub fn quoted_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `name` as a SQLite identifier, quoted when PostgreSQL would, or when it is a keyword of
/// SQLite alone, such as `index`.
pub fn sqlite_ident(name: &str) -> Cow<'_, str> {
    if is_plain_keyword(Dialect::Sqlite, name) {
        Cow::Owned(quoted_ident(name))
    } else {
        ident(name)
    }
}

/// `name` as a statement of `dialect` writes it, quoted only when it has to be: what a
/// person would type. SQL that DataForge runs unseen quotes MySQL's and SQL Server's
/// names always, with [`mysql_ident`] and [`mssql_ident`].
pub fn ident_for(dialect: Dialect, name: &str) -> Cow<'_, str> {
    let (reserved, quoted): (_, fn(&str) -> String) = match dialect {
        Dialect::Postgres => return ident(name),
        Dialect::Sqlite => return sqlite_ident(name),
        Dialect::MySql => (mysql::RESERVED, mysql_ident),
        Dialect::SqlServer => (mssql::RESERVED, mssql_ident),
    };
    // Neither folds case. The words DataForge reads as keywords are quoted too, so that
    // it takes what it wrote for a name.
    let lower = name.to_ascii_lowercase();
    if is_plain_identifier(&lower)
        && reserved.binary_search(&lower.as_str()).is_err()
        && !is_plain_keyword(dialect, name)
    {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(quoted(name))
    }
}

/// How a statement writes its names: [`ident`] for PostgreSQL, or an engine's own rule.
pub(crate) type Quote = fn(&str) -> Cow<'_, str>;

/// The name that an identifier in double quotes, backticks or brackets stands for; `None`
/// when `quoted` is not a whole one.
pub fn unquote_ident(quoted: &str) -> Option<String> {
    let (inner, close) = match quoted.split_at_checked(1)? {
        ("[", rest) => (rest, "]"),
        (quote @ ("\"" | "`"), rest) => (rest, quote),
        _ => return None,
    };
    let inner = inner.strip_suffix(close)?;
    // Inside, the closing quote only comes doubled.
    let doubled = close.repeat(2);
    let closed = inner.split(&doubled).all(|piece| !piece.contains(close));
    closed.then(|| inner.replace(&doubled, close))
}

/// Whether the lower-case `word` must be quoted to be used as a name.
pub(crate) fn is_keyword(word: &str) -> bool {
    KEYWORDS_NEEDING_QUOTES.contains(&word)
}

/// `schema.name` with each part quoted as needed.
pub fn qualified(schema: &str, name: &str) -> String {
    qualified_with(ident, schema, name)
}

/// `schema.name` with each part written by `quote`.
pub(crate) fn qualified_with(quote: Quote, schema: &str, name: &str) -> String {
    format!("{}.{}", quote(schema), quote(name))
}

/// A string literal. Assumes `standard_conforming_strings = on` (the default since
/// PostgreSQL 9.1), where a backslash has no special meaning.
pub fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// `value` as a SQL Server Unicode literal.
pub fn mssql_literal(value: &str) -> String {
    format!("N{}", literal(&mssql_continued(value)))
}

/// `text`, which is to stand inside a SQL Server literal, so that the server reads it
/// whole. T-SQL reads a backslash before a line break as "the string goes on" and drops
/// both, so such a pair is written twice: of the four parts, the server drops the second
/// backslash and line break. Quotes are left as they are.
pub(crate) fn mssql_continued(text: &str) -> String {
    text.replace("\\\r\n", "\\\\\r\n\r\n")
        .replace("\\\n", "\\\\\n\n")
}

/// `bytes` as the hex of `dialect`'s binary literals, as a cell shows them. PostgreSQL's is
/// what its literal has between the quotes.
pub fn binary(dialect: Dialect, bytes: &[u8]) -> String {
    let (start, digits, end): (_, &[u8; 16], _) = match dialect {
        Dialect::Postgres => ("\\x", b"0123456789abcdef", ""),
        Dialect::Sqlite => ("X'", b"0123456789ABCDEF", "'"),
        Dialect::MySql | Dialect::SqlServer => ("0x", b"0123456789ABCDEF", ""),
    };
    let mut text = String::with_capacity(start.len() + 2 * bytes.len() + end.len());
    text.push_str(start);
    for byte in bytes {
        text.push(char::from(digits[usize::from(byte >> 4)]));
        text.push(char::from(digits[usize::from(byte & 0xF)]));
    }
    text.push_str(end);
    text
}

/// Whether `value` is a number that a column of type `type_name`, as any engine's catalog
/// or results write it, holds exactly. Not floating point, where a bare `0.1` compares as
/// `double precision` and misses a `real` 0.1, nor `NaN`, which has no bare form.
pub fn is_exact_number(value: &str, type_name: &str) -> bool {
    is_exact_numeric_type(type_name) && is_decimal_number(value)
}

fn is_exact_numeric_type(type_name: &str) -> bool {
    // `numeric(14,2)`, `bigint unsigned`; an array's `[]` stays.
    let name = type_name.split(['(', ' ']).next().unwrap_or_default();
    let is = |exact: &&str| name.eq_ignore_ascii_case(exact);
    !type_name.ends_with(']') && EXACT_NUMERIC_TYPES.iter().any(is)
}

const EXACT_NUMERIC_TYPES: [&str; 11] = [
    "smallint",
    "integer",
    "bigint",
    "numeric",
    "decimal",
    "int",
    "int2",
    "int4",
    "int8",
    "tinyint",
    "mediumint",
];

/// `-12`, `0.50`: an optional minus, digits and an optional fraction.
fn is_decimal_number(value: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    match unsigned.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(unsigned),
    }
}

fn is_plain_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_plain_names_bare() {
        assert_eq!(ident("orders"), "orders");
        assert_eq!(qualified("sales", "order_items"), "sales.order_items");
    }

    #[test]
    fn each_dialect_quotes_only_the_names_that_need_it() {
        use Dialect::{MySql, Postgres, SqlServer};
        let cases = [
            (MySql, "Orders", "Orders"),
            (MySql, "_line_2", "_line_2"),
            // Reserved by one of the two servers the dialect reads.
            (MySql, "Rank", "`Rank`"),
            (MySql, "returning", "`returning`"),
            // Not reserved, yet read here as a keyword.
            (MySql, "view", "`view`"),
            (MySql, "Order Lines", "`Order Lines`"),
            (MySql, "2024", "`2024`"),
            (MySql, "año", "`año`"),
            (MySql, "a`b", "`a``b`"),
            (MySql, "", "``"),
            (SqlServer, "Orders", "Orders"),
            (SqlServer, "rank", "rank"),
            (SqlServer, "User", "[User]"),
            (SqlServer, "go", "[go]"),
            (SqlServer, "#temp", "[#temp]"),
            (SqlServer, "a]b", "[a]]b]"),
            (Postgres, "Orders", "\"Orders\""),
        ];
        for (dialect, name, expected) in cases {
            assert_eq!(ident_for(dialect, name), expected, "{dialect} {name}");
        }
        assert!(mysql::RESERVED.is_sorted() && mssql::RESERVED.is_sorted());
    }

    #[test]
    fn quotes_mixed_case_special_characters_and_keywords() {
        assert_eq!(ident("Orders"), "\"Orders\"");
        assert_eq!(ident("a b"), "\"a b\"");
        assert_eq!(ident("we\"ird"), "\"we\"\"ird\"");
        assert_eq!(ident("user"), "\"user\"");
        assert_eq!(ident("1abc"), "\"1abc\"");
        assert_eq!(ident(""), "\"\"");
    }

    #[test]
    fn quotes_mysql_names_in_backticks() {
        assert_eq!(mysql_ident("shop"), "`shop`");
        assert_eq!(mysql_ident("we`ird \"db\""), "`we``ird \"db\"`");
    }

    #[test]
    fn quotes_sql_server_names_in_brackets() {
        assert_eq!(mssql_ident("shop"), "[shop]");
        // Only the closing bracket ends a name.
        assert_eq!(mssql_ident("we]ird [db]"), "[we]]ird [db]]]");
    }

    #[test]
    fn quotes_the_keywords_of_sqlite() {
        assert_eq!(sqlite_ident("index"), "\"index\"");
        assert_eq!(sqlite_ident("Transaction"), "\"Transaction\"");
        assert_eq!(sqlite_ident("user"), "\"user\"");
        assert_eq!(sqlite_ident("orders"), "orders");
    }

    #[test]
    fn unquotes_only_whole_quoted_identifiers() {
        let cases = [
            ("\"Orders\"", Some("Orders")),
            ("\"we\"\"ird\"", Some("we\"ird")),
            ("\"open", None),
            ("\"open\"\"", None),
            ("\"", None),
            ("plain", None),
            ("", None),
            ("`we``ird`", Some("we`ird")),
            ("[we]]ird [db]", Some("we]ird [db")),
            ("[open", None),
            ("[open]]", None),
        ];
        for (quoted, name) in cases {
            assert_eq!(unquote_ident(quoted).as_deref(), name, "{quoted}");
        }
    }

    #[test]
    fn doubles_single_quotes_in_literals() {
        assert_eq!(literal("it's"), "'it''s'");
    }

    #[test]
    fn keeps_a_backslash_before_a_line_break_in_sql_server_literals() {
        assert_eq!(mssql_literal("it's \\ here\n"), "N'it''s \\ here\n'");
        assert_eq!(mssql_literal("a\\\nb"), "N'a\\\\\n\nb'");
        assert_eq!(mssql_literal("a\\\r\nb"), "N'a\\\\\r\n\r\nb'");
    }

    #[test]
    fn writes_bytes_as_each_dialect_does() {
        for (dialect, empty, some) in [
            (Dialect::Postgres, "\\x", "\\x00ff4a"),
            (Dialect::MySql, "0x", "0x00FF4A"),
            (Dialect::SqlServer, "0x", "0x00FF4A"),
            (Dialect::Sqlite, "X''", "X'00FF4A'"),
        ] {
            assert_eq!(binary(dialect, &[]), empty, "{dialect}");
            assert_eq!(binary(dialect, &[0x00, 0xFF, 0x4A]), some, "{dialect}");
        }
    }

    #[test]
    fn tells_the_numbers_a_type_holds_exactly() {
        let cases = [
            ("7920", "bigint", true),
            ("-3", "smallint", true),
            ("42", "integer", true),
            ("12.50", "numeric(14,2)", true),
            ("0.5", "numeric", true),
            ("NaN", "numeric", false),
            ("0.1", "real", false),
            ("7920", "text", false),
            ("7920", "integer[]", false),
            ("7.5", "numeric(9,2)[]", false),
            ("7920", "int8", true),
            ("7920", "BIGINT unsigned", true),
            ("1 or true", "integer", false),
            ("", "integer", false),
            ("-", "integer", false),
            ("1.", "numeric", false),
            ("--1", "integer", false),
        ];
        for (value, type_name, expected) in cases {
            assert_eq!(
                is_exact_number(value, type_name),
                expected,
                "{value} {type_name}"
            );
        }
    }
}

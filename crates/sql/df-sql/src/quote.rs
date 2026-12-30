//! Quoting of identifiers and literals: PostgreSQL's unless a function names another
//! engine. Every SQL text DataForge builds goes through these functions.

use std::borrow::Cow;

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

/// The literal to compare a column of type `type_name` (as the catalog writes it) with
/// `value`, the server's text for it. Integer and `numeric` values are written bare.
/// Everything else is a string literal, which the server reads as the column's type:
/// that includes floating point, where a bare `0.1` compares as `double precision`
/// and misses a `real` 0.1, and `NaN`, which has no bare form.
pub fn typed_literal(value: &str, type_name: &str) -> String {
    if is_exact_numeric_type(type_name) && is_decimal_number(value) {
        value.to_owned()
    } else {
        literal(value)
    }
}

fn is_exact_numeric_type(type_name: &str) -> bool {
    matches!(type_name, "smallint" | "integer" | "bigint" | "numeric")
        || (type_name.starts_with("numeric(") && type_name.ends_with(')'))
}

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

/// PostgreSQL 17 keywords that are not "unreserved" (reserved, type/function name and
/// column name keywords): the server's `quote_ident()` quotes these.
const KEYWORDS_NEEDING_QUOTES: &[&str] = &[
    "all",
    "analyse",
    "analyze",
    "and",
    "any",
    "array",
    "as",
    "asc",
    "asymmetric",
    "authorization",
    "between",
    "bigint",
    "binary",
    "bit",
    "boolean",
    "both",
    "case",
    "cast",
    "char",
    "character",
    "check",
    "coalesce",
    "collate",
    "collation",
    "column",
    "concurrently",
    "constraint",
    "create",
    "cross",
    "current_catalog",
    "current_date",
    "current_role",
    "current_schema",
    "current_time",
    "current_timestamp",
    "current_user",
    "dec",
    "decimal",
    "default",
    "deferrable",
    "desc",
    "distinct",
    "do",
    "else",
    "end",
    "except",
    "exists",
    "extract",
    "false",
    "fetch",
    "float",
    "for",
    "foreign",
    "freeze",
    "from",
    "full",
    "grant",
    "greatest",
    "group",
    "grouping",
    "having",
    "ilike",
    "in",
    "initially",
    "inner",
    "inout",
    "int",
    "integer",
    "intersect",
    "interval",
    "into",
    "is",
    "isnull",
    "join",
    "json",
    "json_array",
    "json_arrayagg",
    "json_exists",
    "json_object",
    "json_objectagg",
    "json_query",
    "json_scalar",
    "json_serialize",
    "json_table",
    "json_value",
    "lateral",
    "leading",
    "least",
    "left",
    "like",
    "limit",
    "localtime",
    "localtimestamp",
    "merge_action",
    "national",
    "natural",
    "nchar",
    "none",
    "normalize",
    "not",
    "notnull",
    "null",
    "nullif",
    "numeric",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "out",
    "outer",
    "overlaps",
    "overlay",
    "placing",
    "position",
    "precision",
    "primary",
    "real",
    "references",
    "returning",
    "right",
    "row",
    "select",
    "session_user",
    "setof",
    "similar",
    "smallint",
    "some",
    "substring",
    "symmetric",
    "system_user",
    "table",
    "tablesample",
    "then",
    "time",
    "timestamp",
    "to",
    "trailing",
    "treat",
    "trim",
    "true",
    "union",
    "unique",
    "user",
    "using",
    "values",
    "varchar",
    "variadic",
    "verbose",
    "when",
    "where",
    "window",
    "with",
    "xmlattributes",
    "xmlconcat",
    "xmlelement",
    "xmlexists",
    "xmlforest",
    "xmlnamespaces",
    "xmlparse",
    "xmlpi",
    "xmlroot",
    "xmlserialize",
    "xmltable",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_plain_names_bare() {
        assert_eq!(ident("orders"), "orders");
        assert_eq!(qualified("sales", "order_items"), "sales.order_items");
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
    fn writes_only_exact_numbers_bare() {
        let cases = [
            ("7920", "bigint", "7920"),
            ("-3", "smallint", "-3"),
            ("42", "integer", "42"),
            ("12.50", "numeric(14,2)", "12.50"),
            ("0.5", "numeric", "0.5"),
            ("NaN", "numeric", "'NaN'"),
            ("0.1", "real", "'0.1'"),
            ("7920", "text", "'7920'"),
            ("7920", "integer[]", "'7920'"),
            ("1 or true", "integer", "'1 or true'"),
            ("", "integer", "''"),
            ("-", "integer", "'-'"),
            ("1.", "numeric", "'1.'"),
            ("--1", "integer", "'--1'"),
        ];
        for (value, type_name, expected) in cases {
            assert_eq!(typed_literal(value, type_name), expected, "{type_name}");
        }
    }
}

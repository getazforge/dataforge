//! Quoting of identifiers and literals for PostgreSQL. Every SQL text DataForge builds
//! goes through these functions.

use std::borrow::Cow;

/// Quotes `name` only when PostgreSQL needs it, like the server's `quote_ident()`,
/// so generated SQL stays as readable as what a person would type.
pub fn ident(name: &str) -> Cow<'_, str> {
    if is_plain_identifier(name) && !is_keyword(name) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("\"{}\"", name.replace('"', "\"\"")))
    }
}

/// The name a quoted identifier stands for; `None` when `quoted` is not a whole one.
pub fn unquote_ident(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    // Inside, a quote only comes doubled.
    let closed = inner.split("\"\"").all(|piece| !piece.contains('"'));
    closed.then(|| inner.replace("\"\"", "\""))
}

/// Whether the lower-case `word` must be quoted to be used as a name.
pub(crate) fn is_keyword(word: &str) -> bool {
    KEYWORDS_NEEDING_QUOTES.contains(&word)
}

/// `schema.name` with each part quoted as needed.
pub fn qualified(schema: &str, name: &str) -> String {
    format!("{}.{}", ident(schema), ident(name))
}

/// A string literal. Assumes `standard_conforming_strings = on` (the default since
/// PostgreSQL 9.1), where a backslash has no special meaning.
pub fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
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
    fn unquotes_only_whole_quoted_identifiers() {
        let cases = [
            ("\"Orders\"", Some("Orders")),
            ("\"we\"\"ird\"", Some("we\"ird")),
            ("\"open", None),
            ("\"open\"\"", None),
            ("\"", None),
            ("plain", None),
        ];
        for (quoted, name) in cases {
            assert_eq!(unquote_ident(quoted).as_deref(), name, "{quoted}");
        }
    }

    #[test]
    fn doubles_single_quotes_in_literals() {
        assert_eq!(literal("it's"), "'it''s'");
    }
}

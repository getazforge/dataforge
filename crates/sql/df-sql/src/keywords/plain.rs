//! The keywords of each dialect that are never taken for a name.

use crate::Dialect;

/// Whether `word`, in any case, is a keyword of `dialect` that nobody names a table or a
/// column after without quoting it.
pub fn is_plain_keyword(dialect: Dialect, word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    plain_keywords(dialect).any(|keyword| keyword == word)
}

/// The keywords [`is_plain_keyword`] knows, lower-cased.
pub fn plain_keywords(dialect: Dialect) -> impl Iterator<Item = &'static str> {
    let own = match dialect {
        Dialect::Postgres => POSTGRES,
        Dialect::MySql => MYSQL,
        Dialect::Sqlite => SQLITE,
        Dialect::SqlServer => SQL_SERVER,
    };
    COMMON.iter().chain(own).copied()
}

/// In every dialect.
const COMMON: &[&str] = &[
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "begin",
    "between",
    "by",
    "case",
    "cast",
    "check",
    "column",
    "commit",
    "constraint",
    "create",
    "cross",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "except",
    "exists",
    "foreign",
    "from",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "intersect",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "not",
    "null",
    "on",
    "or",
    "order",
    "outer",
    "over",
    "primary",
    "references",
    "right",
    "rollback",
    "select",
    "set",
    "table",
    "then",
    "union",
    "unique",
    "update",
    "values",
    "view",
    "when",
    "where",
    "with",
];

const POSTGRES: &[&str] = &[
    "analyze",
    "explain",
    "false",
    "fetch",
    "filter",
    "full",
    "grant",
    "ilike",
    "lateral",
    "limit",
    "materialized",
    "natural",
    "offset",
    "recursive",
    "returning",
    "revoke",
    "true",
    "truncate",
    "using",
];

const MYSQL: &[&str] = &[
    "describe",
    "div",
    "duplicate",
    "explain",
    "false",
    "force",
    "grant",
    "ignore",
    "limit",
    "natural",
    "offset",
    "recursive",
    "regexp",
    "replace",
    "revoke",
    "rlike",
    "show",
    "straight_join",
    "true",
    "truncate",
    "use",
    "using",
    "xor",
];

const SQLITE: &[&str] = &[
    "add",
    "attach",
    "autoincrement",
    "detach",
    "escape",
    "explain",
    "full",
    "glob",
    "isnull",
    "limit",
    "natural",
    "nothing",
    "notnull",
    "offset",
    "pragma",
    "raise",
    "recursive",
    "replace",
    "returning",
    "transaction",
    "using",
    "vacuum",
];

const SQL_SERVER: &[&str] = &[
    "apply", "declare", "exec", "execute", "fetch", "full", "go", "grant", "identity", "merge",
    "offset", "output", "percent", "pivot", "print", "revoke", "top", "truncate", "unpivot", "use",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_dialect_adds_its_own_plain_keywords() {
        for dialect in Dialect::ALL {
            assert!(is_plain_keyword(dialect, "Select"), "{dialect}");
            assert!(!is_plain_keyword(dialect, "name"), "{dialect}");
        }
        for (word, dialect) in [
            ("ilike", Dialect::Postgres),
            ("STRAIGHT_JOIN", Dialect::MySql),
            ("pragma", Dialect::Sqlite),
            ("top", Dialect::SqlServer),
        ] {
            let known = Dialect::ALL.map(|other| is_plain_keyword(other, word));
            assert_eq!(known, Dialect::ALL.map(|other| other == dialect), "{word}");
        }
    }
}

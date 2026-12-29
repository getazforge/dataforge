//! Which of the servers that speak MySQL's protocol a session is on, and all that differs
//! between them. The rest of the driver asks here and never tells them apart itself.
//!
//! The server says what it is: a profile saved as MySQL that reaches a MariaDB server
//! works, and the other way round.

use std::borrow::Cow;

use mysql_async::Conn;
use mysql_async::prelude::Queryable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flavor {
    MySql,
    MariaDb,
}

/// `check_constraints` has the name of the table only on MariaDB, where two tables may
/// each have a check of one name. Last, whether the check is part of the column it is
/// named after.
const MYSQL_CHECKS: &str = "select c.constraint_name, c.check_clause, t.enforced = 'YES', 0 \
     from information_schema.table_constraints t \
     join information_schema.check_constraints c \
       on c.constraint_schema = t.constraint_schema and c.constraint_name = t.constraint_name \
     where t.table_schema = ? and t.table_name = ? and t.constraint_type = 'CHECK' \
     order by c.constraint_name";

const MARIADB_CHECKS: &str = "select constraint_name, check_clause, 1, level = 'Column' \
     from information_schema.check_constraints \
     where constraint_schema = ? and table_name = ? \
     order by constraint_name";

const MYSQL_VIEW_TABLES: &str = "select table_schema, table_name \
     from information_schema.view_table_usage \
     where view_schema = ? and view_name = ? \
     order by table_schema, table_name";

/// MariaDB does not list what a view reads, but writes every name of its query in full.
/// An alias or a string can add a table that is only named like one, never hide one.
const MARIADB_VIEW_TABLES: &str = "select t.table_schema, t.table_name \
     from information_schema.views v join information_schema.tables t \
       on locate(concat('`', replace(t.table_schema, '`', '``'), '`.`', \
         replace(t.table_name, '`', '``'), '`'), v.view_definition) > 0 \
     where v.table_schema = ? and v.table_name = ? \
     order by t.table_schema, t.table_name";

const MYSQL_VIEW_ROUTINES: &str = "select specific_schema \
     from information_schema.view_routine_usage \
     where table_schema = ? and table_name = ?";

impl Flavor {
    /// Asks the server just connected to. Its version names MariaDB in every release.
    pub(crate) async fn of(conn: &mut Conn) -> Result<Self, mysql_async::Error> {
        let version: Option<String> = conn.query_first("select version()").await?;
        Ok(Self::from_version(&version.unwrap_or_default()))
    }

    fn from_version(version: &str) -> Self {
        if version.to_ascii_lowercase().contains("mariadb") {
            Self::MariaDb
        } else {
            Self::MySql
        }
    }

    pub(crate) fn product(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
        }
    }

    /// The reference system of a column in `information_schema.columns`.
    pub(crate) fn reference_system(self) -> &'static str {
        match self {
            Self::MySql => "srs_id",
            Self::MariaDb => "null",
        }
    }

    /// What `information_schema.statistics` says of an index part's expression, and of
    /// whether the optimizer sees the index. MariaDB has no index on an expression.
    pub(crate) fn index_columns(self) -> &'static str {
        match self {
            Self::MySql => "expression, index_type, index_comment, is_visible = 'YES'",
            Self::MariaDb => "null, index_type, index_comment, ignored = 'NO'",
        }
    }

    /// The word for an index the optimizer does not see.
    pub(crate) fn hidden_index(self) -> &'static str {
        match self {
            Self::MySql => "INVISIBLE",
            Self::MariaDb => "IGNORED",
        }
    }

    /// The rule the catalog gives a foreign key that names none.
    pub(crate) fn default_rule(self) -> &'static str {
        match self {
            Self::MySql => "NO ACTION",
            Self::MariaDb => "RESTRICT",
        }
    }

    pub(crate) fn checks(self) -> &'static str {
        match self {
            Self::MySql => MYSQL_CHECKS,
            Self::MariaDb => MARIADB_CHECKS,
        }
    }

    pub(crate) fn view_tables(self) -> &'static str {
        match self {
            Self::MySql => MYSQL_VIEW_TABLES,
            Self::MariaDb => MARIADB_VIEW_TABLES,
        }
    }

    /// `None` on MariaDB, which does not list the routines a view calls.
    pub(crate) fn view_routines(self) -> Option<&'static str> {
        (self == Self::MySql).then_some(MYSQL_VIEW_ROUTINES)
    }

    pub(crate) fn has_sequences(self) -> bool {
        self == Self::MariaDb
    }

    /// Whether `column_default` is SQL, with a string in its quotes and `NULL` for a
    /// default nobody gave. MySQL prints the bare value, and marks an expression apart.
    pub(crate) fn defaults_are_sql(self) -> bool {
        self == Self::MariaDb
    }

    /// The SQL of an expression as `information_schema` prints it, which only MySQL
    /// garbles.
    pub(crate) fn expression(self, printed: &str) -> Cow<'_, str> {
        match self {
            Self::MySql => Cow::Owned(as_written(printed)),
            Self::MariaDb => Cow::Borrowed(printed),
        }
    }
}

/// The SQL of an expression as `information_schema` prints it: MySQL 8 escapes its
/// quotes and backslashes once more, and reads its UTF-8 bytes as if each were a
/// character.
fn as_written(printed: &str) -> String {
    let bytes: Option<Vec<u8>> = printed.chars().map(|c| u8::try_from(c).ok()).collect();
    // A text that was not garbled is not the UTF-8 of one byte per character.
    let repaired = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
    let mut chars = repaired.as_deref().unwrap_or(printed).chars();
    let mut written = String::with_capacity(printed.len());
    while let Some(c) = chars.next() {
        match c {
            '\\' => written.extend(chars.next()),
            c => written.push(c),
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_says_which_server_it_is() {
        for (version, flavor) in [
            ("8.4.6", Flavor::MySql),
            ("8.0.36-0ubuntu0.22.04.1", Flavor::MySql),
            ("11.4.14-MariaDB-ubu2404", Flavor::MariaDb),
            ("5.5.5-10.11.6-mariadb", Flavor::MariaDb),
            ("", Flavor::MySql),
        ] {
            assert_eq!(Flavor::from_version(version), flavor, "{version}");
        }
    }

    #[test]
    fn undoes_the_escapes_and_the_double_encoding() {
        for (printed, written) in [
            (
                r"concat(`a`,_utf8mb4\'x\\\'y\')",
                r"concat(`a`,_utf8mb4'x\'y')",
            ),
            (r"_utf8mb4\'\\\\ \\n\'", r"_utf8mb4'\\ \n'"),
            ("`a\u{c3}\u{b1}` <> 1", "`añ` <> 1"),
            ("`añ` + `€`", "`añ` + `€`"),
        ] {
            assert_eq!(as_written(printed), written, "{printed}");
        }
    }
}

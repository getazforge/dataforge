//! The SQL dialects DataForge writes, and what their text looks like. Refactoring lexes
//! every one as PostgreSQL.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Sqlite,
    MySql,
    SqlServer,
}

impl Dialect {
    pub const ALL: [Self; 4] = [Self::Postgres, Self::MySql, Self::Sqlite, Self::SqlServer];

    /// The dialect that displays as `name`, as it is saved.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|dialect| dialect.to_string() == name)
    }

    /// What starts a comment that runs to the end of the line.
    pub fn line_comment_marker(self) -> &'static str {
        match self {
            Self::Postgres | Self::Sqlite | Self::MySql | Self::SqlServer => "--",
        }
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::Sqlite => "SQLite",
            Self::SqlServer => "SQL Server",
        })
    }
}

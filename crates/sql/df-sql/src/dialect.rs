//! The SQL dialects DataForge writes, and what their text looks like. Splitting and
//! refactoring lex every one as PostgreSQL.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Sqlite,
    MySql,
    SqlServer,
}

impl Dialect {
    /// What starts a comment that runs to the end of the line.
    pub fn line_comment_marker(self) -> &'static str {
        match self {
            Self::Postgres | Self::Sqlite | Self::MySql | Self::SqlServer => "--",
        }
    }
}

//! What the text of one SQL dialect looks like. PostgreSQL only until other dialects
//! are lexed.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
}

impl Dialect {
    /// What starts a comment that runs to the end of the line.
    pub fn line_comment_marker(self) -> &'static str {
        match self {
            Self::Postgres => "--",
        }
    }
}

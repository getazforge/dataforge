//! Refactorings of the common table expressions of one statement. They work on the token
//! stream, so names inside strings and comments are never touched, and they refuse with
//! a typed error rather than guess when a name could mean two things. [`cte_names`]
//! and [`sqlite_reads`] only list what a statement names.

pub(crate) mod code;
mod extract;
mod inline;
mod reads;
mod refs;
mod rename;
mod with;

pub use code::Code;
pub use extract::extract_cte;
pub use inline::inline_cte;
pub use reads::sqlite_reads;
pub use rename::rename_cte;
pub use with::cte_names;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RefactorError {
    #[error("the text is not exactly one statement")]
    NotOneStatement,
    #[error("there is no common table expression `{0}`")]
    CteNotFound(String),
    #[error("there is no subquery named `{0}`")]
    SubqueryNotFound(String),
    #[error("`{0}` could mean more than one thing here")]
    Ambiguous(String),
    #[error("the name `{0}` is already in use")]
    NameTaken(String),
    #[error("`{0}` is not used, so there is nowhere to inline it")]
    NotReferenced(String),
    #[error("`{0}` is used {1} times; inlining would run its query once for each")]
    ReferencedMoreThanOnce(String, usize),
    #[error("not supported: {0}")]
    Unsupported(&'static str),
}

#[cfg(test)]
type Table<'a> = &'a [(&'a str, &'a str, Result<&'a str, RefactorError>)];

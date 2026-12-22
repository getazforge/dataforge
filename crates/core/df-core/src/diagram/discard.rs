//! The question asked before anything unsaved is thrown away.

use crate::schema::TableChange;

#[derive(Debug, PartialEq, Eq)]
pub struct DiscardPrompt {
    pub question: &'static str,
    /// What answering Discard would lose.
    pub lost: Vec<Loss>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loss {
    /// The table of a node that is not where it was when the diagram was opened.
    MovedNode(String),
    /// The text of an added note.
    Note(String),
    TableChange(TableChange),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardAnswer {
    Discard,
    /// Keep everything as it is.
    Cancel,
}

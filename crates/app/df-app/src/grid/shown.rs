//! What a cell shows: its value, or a word of the grid's own where there is none.

use gpui_kit::*;

use super::delegate::{GridDelegate, Source};
use super::rows::{DEFAULT, Place};

/// Shown for a cell whose page is still being read.
const UNREAD: &str = "…";
/// Shown for a value that is not there.
const NULL: &str = "NULL";

/// What a cell shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Value(SharedString),
    /// A word of the grid's own in place of a value, set apart from a value that reads
    /// the same.
    Word(&'static str),
}

impl Shown {
    pub fn of(value: &Option<String>) -> Self {
        match value {
            Some(value) => Self::Value(value.clone().into()),
            None => Self::Word(NULL),
        }
    }

    pub fn text(&self) -> SharedString {
        match self {
            Self::Value(value) => value.clone(),
            Self::Word(word) => (*word).into(),
        }
    }

    /// What of it a cell has room for: a value's first line, marked when it has more.
    pub fn line(&self) -> SharedString {
        let text = self.text();
        let line = text.lines().next().map(str::len).unwrap_or_default();
        match line < text.len() {
            true => format!("{} …", &text[..line]).into(),
            false => text,
        }
    }
}

impl GridDelegate {
    /// What the cell of the server's `col`th column shows.
    pub(super) fn cell(&self, row: usize, col: usize) -> Shown {
        if let Place::New(new) = self.place(row) {
            let typed = self.new_value(new, col);
            return typed.map_or(Shown::Word(DEFAULT), Shown::of);
        }
        let value = match &self.source {
            Source::Empty => None,
            Source::Table(pages) => match pages.value(row as u64, col) {
                Some(value) => Some(value),
                None => return Shown::Word(UNREAD),
            },
            Source::Result(rows) => rows.get(row).and_then(|cells| cells.get(col)),
        };
        value.map_or(Shown::Value(SharedString::default()), Shown::of)
    }
}

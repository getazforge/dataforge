//! What a cell shows: its value, or a word of the grid's own where there is none.

use gpui_kit::*;

use super::column::Holds;
use super::delegate::{GridDelegate, Source};
use super::rows::DEFAULT;
use crate::backend::Place;

/// Shown for a cell whose page is still being read.
const UNREAD: &str = "…";

/// What a cell shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Value(SharedString),
    /// A word of the grid's own in place of a value, set apart from a value that reads
    /// the same.
    Word(SharedString),
}

impl Shown {
    pub fn text(&self) -> SharedString {
        match self {
            Self::Value(text) | Self::Word(text) => text.clone(),
        }
    }
}

impl GridDelegate {
    /// What the server's `col`th column holds.
    pub(super) fn holds(&self, col: usize) -> Holds {
        let column = self.schema.get(col);
        column.map_or(Holds::Other, |column| Holds::of(&column.type_name))
    }

    /// `shown` as a cell of the server's `col`th column has room for it.
    pub(super) fn line(&self, col: usize, shown: &Shown) -> SharedString {
        match shown {
            Shown::Value(value) => {
                let line = self.look.line(value, self.holds(col));
                line.into_owned().into()
            }
            Shown::Word(word) => word.clone(),
        }
    }

    /// A value, or the word for one that is not there.
    fn shown(&self, value: &Option<String>) -> Shown {
        match value {
            Some(value) => Shown::Value(value.clone().into()),
            None => Shown::Word(self.look.null_text.clone()),
        }
    }

    /// What the cell of the server's `col`th column shows.
    pub(super) fn cell(&self, row: usize, col: usize) -> Shown {
        if let Place::New(new) = self.place(row) {
            let typed = self.new_value(new, col);
            return typed.map_or(Shown::Word(DEFAULT.into()), |value| self.shown(value));
        }
        let value = match &self.source {
            Source::Empty => None,
            Source::Table(pages) => match pages.value(row as u64, col) {
                Some(value) => Some(value),
                None => return Shown::Word(UNREAD.into()),
            },
            Source::Result(rows) => rows.get(row).and_then(|cells| cells.get(col)),
        };
        value.map_or(Shown::Value(SharedString::default()), |value| {
            self.shown(value)
        })
    }
}

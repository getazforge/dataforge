//! The row whose statement the server refused in a submit, marked until the pending changes
//! or the rows are others.

use gpui_kit::component::table::TableState;
use gpui_kit::{Context, SharedString};

use super::delegate::{GridDelegate, Source, Status};
use super::navigate::reveal;
use crate::backend::{Failure, Place};

#[derive(Debug)]
pub(super) struct FailedRow {
    place: Place,
    message: SharedString,
    /// The delegate's generation and reads when it failed.
    at: (u64, u64),
}

impl GridDelegate {
    /// What the server said of the row, if the last submit stopped at it.
    pub(super) fn failure_of(&self, row: usize) -> Option<&SharedString> {
        let failed = self.failed.as_ref()?;
        let current = failed.at == (self.generation, self.reads);
        (current && failed.place == self.place(row)).then_some(&failed.message)
    }

    /// The table's rows with a pending change.
    pub(super) fn changed_rows(&self) -> Vec<u64> {
        match &self.source {
            Source::Table(pages) => pages.changed(),
            _ => Vec::new(),
        }
    }
}

/// Says why a submit failed, marks the row it failed at and brings it on screen.
pub(super) fn show_failure(
    state: &mut TableState<GridDelegate>,
    failure: Failure,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate_mut();
    delegate.status = Status::Error(failure.message.clone());
    let Some(place) = failure.row else {
        return;
    };
    delegate.failed = Some(FailedRow {
        place,
        message: failure.message.into(),
        at: (delegate.generation, delegate.reads),
    });
    let row = match place {
        Place::Held(row) => row,
        Place::New(new) => delegate.known_rows() + new,
    };
    reveal(state, row, cx);
}

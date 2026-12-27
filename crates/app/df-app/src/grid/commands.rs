//! The row commands of the open table: their keys, which work while the grid has the
//! focus, and what the palette and the main menu need to run them from there.

use df_core::commands::Command;
use df_core::keymap::Action;
use gpui_kit::*;

use super::GridPanel;
use super::editor::{CONTEXT, SubmitChanges};
use crate::shortcuts::bind;

actions!(
    grid,
    [AddRow, CloneRow, DeleteRows, RevertSelected, PreviewChanges]
);

/// A command of the grid, as the palette and the main menu name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCommand {
    Add,
    Clone,
    Delete,
    Revert,
    Preview,
    Submit,
}

impl RowCommand {
    pub fn of(command: &Command) -> Option<Self> {
        [
            (Action::AddRow.id(), Self::Add),
            (Action::CloneRow.id(), Self::Clone),
            (Action::DeleteRows.id(), Self::Delete),
            (Action::RevertSelected.id(), Self::Revert),
            ("preview_changes", Self::Preview),
            (Action::Submit.id(), Self::Submit),
        ]
        .into_iter()
        .find_map(|(id, row)| (command.id() == id).then_some(row))
    }

    /// What the grid that has the focus is sent.
    pub fn action(self) -> Box<dyn gpui_kit::Action> {
        match self {
            Self::Add => Box::new(AddRow),
            Self::Clone => Box::new(CloneRow),
            Self::Delete => Box::new(DeleteRows),
            Self::Revert => Box::new(RevertSelected),
            Self::Preview => Box::new(PreviewChanges),
            Self::Submit => Box::new(SubmitChanges),
        }
    }
}

/// Whether `focus` is in the grid of an open table, which the row commands act on.
pub fn takes_row_commands(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    window.is_action_available_in(&AddRow, focus, cx)
}

pub(super) fn bind_keys(cx: &mut App) {
    bind(Action::AddRow, AddRow, CONTEXT, cx);
    bind(Action::CloneRow, CloneRow, CONTEXT, cx);
    bind(Action::DeleteRows, DeleteRows, CONTEXT, cx);
    bind(Action::RevertSelected, RevertSelected, CONTEXT, cx);
    bind(Action::Submit, SubmitChanges, CONTEXT, cx);
}

impl GridPanel {
    /// Handles the row commands on the element around an open table.
    pub(super) fn on_row_commands(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        grid.on_action(cx.listener(|this, _: &AddRow, window, cx| this.add_row(window, cx)))
            .on_action(cx.listener(|this, _: &CloneRow, window, cx| this.clone_row(window, cx)))
            .on_action(cx.listener(|this, _: &DeleteRows, window, cx| this.delete_row(window, cx)))
            .on_action(cx.listener(|this, _: &RevertSelected, window, cx| {
                this.revert_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviewChanges, window, cx| {
                this.preview(window, cx);
            }))
    }
}

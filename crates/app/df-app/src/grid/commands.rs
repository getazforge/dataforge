//! The commands of the grid, on the open table's rows and on the columns: their keys, which work while the grid has the
//! focus, and what the palette and the main menu need to run them from there.

use df_core::commands::Command;
use df_core::keymap::Action;
use gpui_kit::component::input::{Cut, Paste};
use gpui_kit::*;

use super::GridPanel;
use super::copy::CopySelection;
use super::editor::{CONTEXT, EditCell, SubmitChanges};
use super::value::ShowValue;
use crate::shortcuts::bind;

actions!(
    grid,
    [
        AddRow,
        CloneRow,
        DeleteRows,
        RevertSelected,
        PreviewChanges,
        ManageColumns,
        OrderByColumn,
        AddToOrder,
        ClearOrder,
        RecordView,
        GoToRelated,
        GoToRow
    ]
);

/// A command of the grid, as the palette and the main menu name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridCommand {
    Add,
    Clone,
    Delete,
    Revert,
    Preview,
    Submit,
    ManageColumns,
    OrderByColumn,
    AddToOrder,
    ClearOrder,
    RecordView,
    GoToRelated,
    GoToRow,
    ShowValue,
}

impl GridCommand {
    pub fn of(command: &Command) -> Option<Self> {
        [
            (Action::AddRow.id(), Self::Add),
            (Action::CloneRow.id(), Self::Clone),
            (Action::DeleteRows.id(), Self::Delete),
            (Action::RevertSelected.id(), Self::Revert),
            ("preview_changes", Self::Preview),
            (Action::Submit.id(), Self::Submit),
            (Action::ManageColumns.id(), Self::ManageColumns),
            ("order_by_column", Self::OrderByColumn),
            ("add_to_order", Self::AddToOrder),
            ("clear_order", Self::ClearOrder),
            (Action::RecordView.id(), Self::RecordView),
            (Action::GoToRelated.id(), Self::GoToRelated),
            (Action::GoToRow.id(), Self::GoToRow),
            (Action::ValuePanel.id(), Self::ShowValue),
        ]
        .into_iter()
        .find_map(|(id, does)| (command.id() == id).then_some(does))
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
            Self::ManageColumns => Box::new(ManageColumns),
            Self::OrderByColumn => Box::new(OrderByColumn),
            Self::AddToOrder => Box::new(AddToOrder),
            Self::ClearOrder => Box::new(ClearOrder),
            Self::RecordView => Box::new(RecordView),
            Self::GoToRelated => Box::new(GoToRelated),
            Self::GoToRow => Box::new(GoToRow),
            Self::ShowValue => Box::new(ShowValue),
        }
    }
}

/// Which commands the grid that has the focus takes. The columns of a console's result
/// can be managed and its records shown too, but its rows cannot be changed or ordered.
#[derive(Clone, Copy, Debug, Default)]
pub struct Takes {
    rows: bool,
    columns: bool,
    order: bool,
    related: bool,
    row: bool,
    value: bool,
    /// The focus is among the cells, or in the editor of one.
    pub cells: bool,
    /// Something is selected to copy.
    pub copy: bool,
    /// The selected cell can be cut.
    pub cut: bool,
    /// The selected cells can be pasted over.
    pub paste: bool,
}

impl Takes {
    /// None unless `focus` is in a grid.
    pub fn of(focus: Option<&FocusHandle>, window: &Window, cx: &App) -> Self {
        let Some(focus) = focus else {
            return Self::default();
        };
        Self {
            rows: window.is_action_available_in(&AddRow, focus, cx),
            columns: window.is_action_available_in(&ManageColumns, focus, cx),
            order: window.is_action_available_in(&ClearOrder, focus, cx),
            related: window.is_action_available_in(&GoToRelated, focus, cx),
            row: window.is_action_available_in(&GoToRow, focus, cx),
            value: window.is_action_available_in(&ShowValue, focus, cx),
            cells: window.is_action_available_in(&EditCell, focus, cx),
            copy: window.is_action_available_in(&CopySelection, focus, cx),
            cut: window.is_action_available_in(&Cut, focus, cx),
            paste: window.is_action_available_in(&Paste, focus, cx),
        }
    }

    pub fn accept(self, command: GridCommand) -> bool {
        match command {
            GridCommand::ManageColumns | GridCommand::RecordView => self.columns,
            GridCommand::OrderByColumn | GridCommand::AddToOrder | GridCommand::ClearOrder => {
                self.order
            }
            GridCommand::GoToRelated => self.related,
            GridCommand::GoToRow => self.row,
            GridCommand::ShowValue => self.value,
            _ => self.rows,
        }
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    bind(Action::AddRow, AddRow, CONTEXT, cx);
    bind(Action::CloneRow, CloneRow, CONTEXT, cx);
    bind(Action::DeleteRows, DeleteRows, CONTEXT, cx);
    bind(Action::RevertSelected, RevertSelected, CONTEXT, cx);
    bind(Action::Submit, SubmitChanges, CONTEXT, cx);
    bind(Action::ManageColumns, ManageColumns, CONTEXT, cx);
    bind(Action::RecordView, RecordView, CONTEXT, cx);
    bind(Action::GoToRelated, GoToRelated, CONTEXT, cx);
    bind(Action::GoToRow, GoToRow, CONTEXT, cx);
    bind(Action::ValuePanel, ShowValue, CONTEXT, cx);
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

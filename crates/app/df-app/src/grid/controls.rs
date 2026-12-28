//! The open table's buttons above the grid: adding and deleting rows, and what to do
//! with the changes that wait.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::*;

use super::{GridPanel, label};

impl GridPanel {
    pub(super) fn row_controls(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let table = self.table.read(cx);
        let delegate = table.delegate();
        delegate.table_rows()?;
        let deletable = delegate.deletion(table.selection()).is_some();
        let add = Button::new("add-row")
            .label("Add row")
            .on_click(cx.listener(|this, _, window, cx| this.add_row(window, cx)));
        let delete = Button::new("delete-row")
            .label("Delete row")
            .disabled(!deletable)
            .on_click(cx.listener(|this, _, window, cx| this.delete_row(window, cx)));
        Some(
            h_flex()
                .gap_1()
                .child(add.ghost().xsmall())
                .child(delete.ghost().xsmall()),
        )
    }

    /// How many changes wait, and the buttons that show, send or drop them.
    pub(super) fn pending_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let table = self.table.read(cx);
        let pending = table.delegate().pending;
        if pending == 0 {
            return None;
        }
        let revertible = table.delegate().can_revert(table.selection());
        let preview = Button::new("preview-changes")
            .label("Preview")
            .on_click(cx.listener(|this, _, window, cx| this.preview(window, cx)));
        let submit = Button::new("submit-changes")
            .label("Submit")
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let revert_selected = Button::new("revert-selected")
            .label("Revert selected")
            .disabled(!revertible)
            .on_click(cx.listener(|this, _, window, cx| this.revert_selected(window, cx)));
        let revert = Button::new("revert-changes")
            .label("Revert")
            .on_click(cx.listener(|this, _, window, cx| this.revert(window, cx)));
        Some(
            h_flex()
                .gap_1()
                .child(label("grid-pending", format!("{pending} pending")))
                .child(preview.ghost().xsmall())
                .child(submit.ghost().xsmall())
                .child(revert_selected.ghost().xsmall())
                .child(revert.ghost().xsmall()),
        )
    }
}

//! "New table" on a schema: a dialog that shows the `create table` script of what the
//! user fills in, and runs it.

#[cfg(test)]
mod tests;
mod view;

use df_core::commands::Command;
use gpui_kit::*;

use super::ExplorerPanel;
use super::actions::OpenConfirmation;
use super::confirm::ConfirmEvent;
use super::model::Node;
use crate::dialog::open_dialog;
use view::NewTableView;

impl ExplorerPanel {
    /// Opens the dialog for a new table in the schema of `node`.
    pub(super) fn new_table(
        &mut self,
        command: &Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (schema, engine) = (node.schema.clone(), self.engine);
        let view = cx.new(|cx| NewTableView::new(schema.clone(), engine, window, cx));
        let title = SharedString::from(command.title());
        let dialog = open_dialog(title, &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &ConfirmEvent, window, cx| match event {
                ConfirmEvent::Stop => this.backend.stop_action(),
                ConfirmEvent::Run => {
                    // The button is disabled while there is no script to run.
                    if let Some(Ok(confirmation)) = view.read(cx).script(cx) {
                        let answer = this.backend.create_table(confirmation);
                        let changed = Some(schema.clone());
                        this.await_action(answer, view.clone(), dialog, changed, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
    }
}

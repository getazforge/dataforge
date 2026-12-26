//! "Edit table": a dialog with the table's columns as the server has them, the `alter
//! table` script of what the user changes, and the run of it.

mod draft;
#[cfg(test)]
mod tests;
mod view;

use gpui_kit::*;

use super::ExplorerPanel;
use super::actions::OpenConfirmation;
use super::confirm::ConfirmEvent;
use super::model::Node;
use crate::dialog::open_dialog;
use view::EditTableView;

impl ExplorerPanel {
    /// Opens the dialog on the table of `node` and reads its columns.
    pub(super) fn edit_table(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        let (schema, table, engine) = (node.schema.clone(), node.name.clone(), self.engine);
        let definition = self.backend.table_definition(&schema, &table);
        let title = SharedString::from(table.clone());
        let view = cx.new(|_| EditTableView::new(schema.clone(), table, engine));
        let dialog = open_dialog(title, &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &ConfirmEvent, window, cx| match event {
                ConfirmEvent::Stop => this.backend.stop_action(),
                ConfirmEvent::Run => {
                    // The button is disabled while there is no script to run.
                    if let Some(Ok(confirmation)) = view.read(cx).script() {
                        let answer = this.backend.run_script(confirmation);
                        let changed = Some(schema.clone());
                        this.await_action(answer, view.clone(), dialog, changed, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
        cx.spawn_in(window, async move |_, cx| {
            let definition = definition.await;
            // Fails only when the window is gone, and the dialog with it.
            let _ = view.update_in(cx, |view, window, cx| view.loaded(definition, window, cx));
        })
        .detach();
    }
}

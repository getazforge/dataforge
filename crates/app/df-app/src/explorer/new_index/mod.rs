//! "New index" on a table: a dialog that shows the `create index` statement of what the
//! user picks, and runs it.

#[cfg(test)]
mod tests;
mod view;

use gpui_kit::*;

use super::ExplorerPanel;
use super::actions::OpenConfirmation;
use super::confirm::ConfirmEvent;
use super::model::Node;
use crate::backend::Backend;
use crate::dialog::open_dialog;
use view::NewIndexView;

impl ExplorerPanel {
    /// Opens the dialog on the table of `node` and reads its columns.
    pub(super) fn new_index(
        &mut self,
        node: &Node,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (source, engine) = (node.source, backend.engine());
        let (schema, table) = (node.schema.clone(), node.name.clone());
        let details = backend.table_details(&schema, &table);
        let view = cx.new(|cx| NewIndexView::new(schema.clone(), table, engine, window, cx));
        let dialog = open_dialog("New index".into(), &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &ConfirmEvent, window, cx| match event {
                ConfirmEvent::Stop => backend.stop_action(),
                ConfirmEvent::Run => {
                    // The button is disabled while there is no script to run.
                    if let Some(Ok(confirmation)) = view.read(cx).script(cx) {
                        let answer = backend.run_script(confirmation);
                        let changed = (source, Some(schema.clone()));
                        this.await_action(answer, view.clone(), dialog, changed, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
        cx.spawn(async move |_, cx| {
            let details = details.await;
            view.update(cx, |view, cx| view.loaded(details, cx));
        })
        .detach();
    }
}

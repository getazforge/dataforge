//! What the commands of an object's menu do.

use df_core::DbObject;
use df_core::ObjectAction;
use df_core::commands::Command;
use df_sql::quote;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::*;

use super::confirm::{ConfirmEvent, ConfirmView};
use super::menu::Run;
use super::model::Node;
use super::{ExplorerPanel, NewQueryRequested};

pub(super) struct OpenConfirmation {
    _events: Subscription,
}

impl ExplorerPanel {
    pub(super) fn run(
        &mut self,
        run: Run,
        command: &'static Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match run {
            Run::OpenData => self.output.update(cx, |output, cx| {
                output.open_table(&node.schema, &node.name, cx)
            }),
            Run::NewQuery => cx.emit(NewQueryRequested),
            Run::CopyName => copy(node.name.clone(), cx),
            Run::CopyQualifiedName => copy(quote::qualified(&node.schema, &node.name), cx),
            Run::Refresh => self.list_schema(node.schema.clone(), cx),
            Run::Confirm => self.confirm(command, node, window, cx),
        }
    }

    /// Opens the dialog that shows the command's statement.
    fn confirm(
        &mut self,
        command: &'static Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = command.object_action(&node.kind, &node.schema, &node.name, &node.name);
        let Some(action) = action else {
            return;
        };
        let engine = self.engine;
        let view = cx.new(|cx| ConfirmView::new(action, &node.name, engine, window, cx));
        let title = SharedString::from(command.title());
        let dialog = open_dialog(title, &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &ConfirmEvent, window, cx| match event {
                ConfirmEvent::Stop => this.backend.stop_action(),
                ConfirmEvent::Run => {
                    // The button is disabled while there is no statement to run.
                    if let Ok(confirmation) = view.read(cx).statement() {
                        let answer = this.backend.run_action(confirmation);
                        this.await_action(answer, view.clone(), dialog, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
    }

    /// Closes the dialog and lists again what the statement changed; a failure stays
    /// in the dialog.
    fn await_action(
        &mut self,
        answer: impl Future<Output = Result<(), String>> + 'static,
        view: Entity<ConfirmView>,
        dialog: DialogId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    match changed_schema(view.read(cx).action()) {
                        Some(schema) => this.list_schema(schema.to_owned(), cx),
                        None => this.list_schemas(cx),
                    }
                }
                Err(error) => view.update(cx, |view, cx| view.failed(error, cx)),
            })
        })
        .detach();
    }
}

fn copy(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// The schema whose objects the action changes; `None` when it changes the schema list.
fn changed_schema(action: &ObjectAction) -> Option<&str> {
    match action {
        ObjectAction::Truncate { schema, .. } => Some(schema),
        ObjectAction::Drop { object, .. } | ObjectAction::Rename { object, .. } => match object {
            DbObject::Schema { .. } => None,
            DbObject::Table { schema, .. }
            | DbObject::View { schema, .. }
            | DbObject::MaterializedView { schema, .. } => Some(schema),
        },
    }
}

/// A modal that only its Cancel button and Escape close, and neither while the
/// statement runs.
fn open_dialog(
    title: SharedString,
    view: &Entity<ConfirmView>,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let view = view.clone();
    let unfocused = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        // The builder runs again on rebuilds, which must not take the focus back.
        if unfocused.replace(false)
            && let Some(input) = view.read(cx).name_input()
        {
            input.focus_handle(cx).focus(window, cx);
        }
        let running = view.clone();
        dialog
            .title(title.clone())
            .close_button(false)
            .overlay_closable(false)
            // Enter runs nothing: a destructive statement takes a click on Run.
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| !running.read(cx).is_running())
            .child(view.clone())
    })
}

//! What the commands on an object do, chosen from its menu or from the palette.

use df_core::DbObject;
use df_core::ObjectAction;
use df_core::commands::Command;
use df_core::keymap::Action;
use df_sql::quote;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::*;

use super::confirm::{ConfirmEvent, ConfirmView};
use super::model::Node;
use super::{ExplorerPanel, NewQueryRequested, ddl};

pub(super) struct OpenConfirmation {
    _events: Subscription,
}

/// How a command runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    OpenData,
    NewQuery,
    CopyName,
    CopyQualifiedName,
    Refresh,
    GenerateDdl,
    /// Confirm the command's statement, then run it.
    Confirm,
}

impl Run {
    /// `None` for a command the app cannot run yet.
    pub(super) fn of(command: &Command) -> Option<Self> {
        if command.is_destructive() {
            return Some(Self::Confirm);
        }
        let id = command.id();
        if id == Action::OpenData.id() {
            Some(Self::OpenData)
        } else if id == Action::Refresh.id() {
            Some(Self::Refresh)
        } else {
            match id {
                "new_query" => Some(Self::NewQuery),
                "copy_name" => Some(Self::CopyName),
                "copy_qualified_name" => Some(Self::CopyQualifiedName),
                "generate_ddl" => Some(Self::GenerateDdl),
                _ => None,
            }
        }
    }
}

/// Whether [`ExplorerPanel::run_command`] does anything with `command` on `node`.
pub fn can_run(command: &Command, node: &Node) -> bool {
    command.applies_to(&node.kind)
        && match Run::of(command) {
            // The command is offered for every kind, the scripts only for some.
            Some(Run::GenerateDdl) => ddl::request(node).is_some(),
            run => run.is_some(),
        }
}

impl ExplorerPanel {
    /// Runs a command on an object. Does nothing unless [`can_run`].
    pub fn run_command(
        &mut self,
        command: &'static Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = Run::of(command).filter(|_| can_run(command, node)) else {
            return;
        };
        match run {
            Run::OpenData => self.open_data(node, cx),
            Run::NewQuery => cx.emit(NewQueryRequested),
            Run::CopyName => copy(node.name.clone(), cx),
            Run::CopyQualifiedName => copy(quote::qualified(&node.schema, &node.name), cx),
            Run::Refresh => self.list_schema(node.schema.clone(), cx),
            Run::GenerateDdl => self.generate_ddl(node, cx),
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

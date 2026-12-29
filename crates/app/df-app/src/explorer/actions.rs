//! What the commands on an object do, chosen from its menu or from the palette.

use df_core::commands::Command;
use df_core::keymap::Action;
use df_core::{DbObject, Format, ObjectAction, ObjectKind};
use df_driver_api::Engine;
use df_sql::quote;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::confirm::{ConfirmEvent, ConfirmView};
use super::model::Node;
use super::transfer::can_import;
use super::{ExplorerPanel, NewQueryRequested, ddl};
use crate::dialog::{DialogBody, open_dialog};
use crate::production;

pub(super) struct OpenConfirmation {
    pub(super) _events: Subscription,
}

impl DialogBody for ConfirmView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        self.first_input()
    }

    fn is_running(&self) -> bool {
        self.is_running()
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.failed(error, cx);
    }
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
    NewTable,
    EditTable,
    Export,
    Import,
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
        } else if id == Action::EditTable.id() {
            Some(Self::EditTable)
        } else if id == Action::Refresh.id() {
            Some(Self::Refresh)
        } else {
            match id {
                "new_query" => Some(Self::NewQuery),
                "copy_name" => Some(Self::CopyName),
                "copy_qualified_name" => Some(Self::CopyQualifiedName),
                "generate_ddl" => Some(Self::GenerateDdl),
                "new_table" => Some(Self::NewTable),
                "export" => Some(Self::Export),
                "import" => Some(Self::Import),
                _ => None,
            }
        }
    }
}

/// Whether [`ExplorerPanel::run_command`] does anything with `command` on `node` of an
/// `engine` data source.
pub fn can_run(command: &Command, node: &Node, engine: Engine) -> bool {
    command.applies_to(&node.kind)
        && match Run::of(command) {
            // Their statements are SQL.
            Some(
                Run::Confirm | Run::GenerateDdl | Run::NewTable | Run::EditTable | Run::Export,
            ) if engine == Engine::MongoDb => false,
            // The command is offered for every kind, the scripts only for some.
            Some(Run::GenerateDdl) => ddl::request(node).is_some(),
            Some(Run::Import) => can_import(engine),
            // A routine's statement takes its signature, and not every engine writes it.
            Some(Run::Confirm) if node.kind == ObjectKind::Routine => {
                object_action(command, node).is_some_and(|action| action.preview(engine).is_ok())
            }
            run => run.is_some(),
        }
}

/// The action of a destructive command on `node`, renaming it to its own name.
fn object_action(command: &Command, node: &Node) -> Option<ObjectAction> {
    command.object_action(
        &node.kind,
        &node.schema,
        &node.name,
        node.routine.as_ref(),
        &node.name,
    )
}

impl ExplorerPanel {
    /// The engine [`can_run`] takes.
    pub fn engine(&self) -> Engine {
        self.engine
    }

    /// Runs a command on an object. Does nothing unless [`can_run`].
    pub fn run_command(
        &mut self,
        command: &'static Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = Run::of(command).filter(|_| can_run(command, node, self.engine));
        let Some(run) = run else {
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
            Run::NewTable => self.new_table(command, node, window, cx),
            Run::EditTable => self.edit_table(node, window, cx),
            // The menu offers the other formats.
            Run::Export => self.export(node, Format::Csv, cx),
            Run::Import => self.import(node, window, cx),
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
        let Some(action) = object_action(command, node) else {
            return;
        };
        let engine = self.engine;
        let production = production::is_production(&self.backend.source_name(), cx);
        let view =
            cx.new(|cx| ConfirmView::new(action, &node.name, engine, production, window, cx));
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
                        let changed = changed_schema(view.read(cx).action()).map(str::to_owned);
                        this.await_action(answer, view.clone(), dialog, changed, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
    }

    /// Closes the dialog and lists again what the statement changed: the `changed`
    /// schema's objects, or the schemas. A failure stays in the dialog.
    pub(super) fn await_action<V: DialogBody>(
        &mut self,
        answer: impl Future<Output = Result<(), String>> + 'static,
        view: Entity<V>,
        dialog: DialogId,
        changed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    match changed {
                        Some(schema) => this.list_schema(schema, cx),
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
            | DbObject::MaterializedView { schema, .. }
            | DbObject::Routine { schema, .. } => Some(schema),
        },
    }
}

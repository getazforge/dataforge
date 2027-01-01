//! What the commands on an object do, chosen from its menu or from the palette.

use std::rc::Rc;

use df_core::commands::Command;
use df_core::dump::dump_tools;
use df_core::grid::full_text::can_search;
use df_core::import;
use df_core::keymap::Action;
use df_core::transfer::TableId;
use df_core::{DbObject, ObjectAction, ObjectKind};
use df_driver_api::Engine;
use df_sql::quote;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::bookmarks::Target;
use super::confirm::{ConfirmEvent, ConfirmView};
use super::model::Node;
use super::transfer::{self, ImportInto};
use super::{DiagramRequested, ExplorerPanel, NewQueryRequested, UsagesRequested, ddl};
use crate::backend::{Backend, SourceKey};
use crate::data_transfer::{self, TableAt};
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
    Document,
    FindUsages,
    Diagram,
    SearchText,
    ToggleBookmark,
    /// Confirm the command's statement, then run it.
    Confirm,
    NewTable,
    EditTable,
    Export,
    Import,
    CopyTable,
    CompareData,
    CompareStructure,
    Dump,
    Restore,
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
        } else if id == Action::QuickDocumentation.id() {
            Some(Self::Document)
        } else if id == Action::FindUsages.id() {
            Some(Self::FindUsages)
        } else if id == Action::FullTextSearch.id() {
            Some(Self::SearchText)
        } else if id == Action::ToggleBookmark.id() {
            Some(Self::ToggleBookmark)
        } else {
            match id {
                "new_query" => Some(Self::NewQuery),
                "copy_name" => Some(Self::CopyName),
                "copy_qualified_name" => Some(Self::CopyQualifiedName),
                "diagram" => Some(Self::Diagram),
                "generate_ddl" => Some(Self::GenerateDdl),
                "new_table" => Some(Self::NewTable),
                "export" => Some(Self::Export),
                "import" => Some(Self::Import),
                "copy_table" => Some(Self::CopyTable),
                "compare_data" => Some(Self::CompareData),
                "compare_structure" => Some(Self::CompareStructure),
                "dump" => Some(Self::Dump),
                "restore" => Some(Self::Restore),
                _ => None,
            }
        }
    }
}

/// Whether the app can run `command` on `node` of an `engine` data source.
pub(super) fn can_run(command: &Command, node: &Node, engine: Engine) -> bool {
    command.applies_to(&node.kind)
        && match Run::of(command) {
            // Their statements are SQL.
            Some(
                Run::Confirm
                | Run::GenerateDdl
                | Run::NewTable
                | Run::EditTable
                | Run::Export
                | Run::FindUsages,
            ) if engine == Engine::MongoDb => false,
            Some(Run::CopyTable | Run::CompareData | Run::Diagram) => {
                !matches!(engine, Engine::MongoDb | Engine::Redis)
            }
            Some(Run::CompareStructure) => engine == Engine::Postgres,
            Some(Run::Dump | Run::Restore) => !dump_tools(engine).is_empty(),
            // The command is offered for every kind, the scripts only for some.
            Some(Run::GenerateDdl) => ddl::request(node).is_some(),
            Some(Run::Import) => import::supports(engine),
            Some(Run::SearchText) => can_search(engine),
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
    /// Whether [`Self::run_command`] does anything with `command` on `node`.
    pub fn accepts(&self, command: &Command, node: &Node) -> bool {
        self.backend_of(node)
            .is_some_and(|backend| can_run(command, node, backend.engine()))
            && (Run::of(command) != Some(Run::CompareStructure)
                || !self.other_schemas(node).is_empty())
    }

    /// Runs a command on an object. Does nothing unless it [accepts](Self::accepts) it.
    pub fn run_command(
        &mut self,
        command: &'static Command,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = Run::of(command).filter(|_| self.accepts(command, node));
        let (Some(run), Some(backend)) = (run, self.backend_of(node).cloned()) else {
            return;
        };
        match run {
            Run::OpenData => self.open_data(node, cx),
            Run::NewQuery => cx.emit(NewQueryRequested(backend)),
            Run::CopyName => copy(node.name.clone(), cx),
            Run::CopyQualifiedName => copy(quote::qualified(&node.schema, &node.name), cx),
            Run::Refresh => self.list_schema(node.source, node.schema.clone(), cx),
            Run::GenerateDdl => self.generate_ddl(node, cx),
            Run::Document => self.open_document(node, window, cx),
            Run::FindUsages => cx.emit(UsagesRequested(node.clone())),
            Run::Diagram => cx.emit(DiagramRequested {
                backend,
                schema: node.name.clone(),
            }),
            Run::SearchText => self.search_text(node, backend, window, cx),
            Run::ToggleBookmark => self.toggle_bookmark(&Target::Object(node.clone()), cx),
            Run::Confirm => self.confirm(command, node, backend, window, cx),
            Run::NewTable => self.new_table(node, backend, cx),
            Run::EditTable => self.edit_table(node, backend, None, cx),
            Run::Export => transfer::export(node, backend, window, cx),
            Run::Import => {
                let into = ImportInto {
                    source: backend,
                    schema: node.schema.clone(),
                    table: (node.kind != ObjectKind::Schema).then(|| node.name.clone()),
                    output: self.output.clone(),
                };
                transfer::import(into, Rc::new(Self::relist(cx)), window, cx);
            }
            Run::CopyTable => self.copy_table(node, backend, window, cx),
            Run::CompareData => {
                let left = table_at(node, backend);
                let output = self.output.clone();
                data_transfer::compare_with(left, &self.sources, output, window, cx);
            }
            Run::CompareStructure => self.compare_structure(node, backend, window, cx),
            Run::Dump => self.dump(node.source, Some(node.name.clone()), window, cx),
            Run::Restore => self.restore(node.source, Some(node.name.clone()), window, cx),
        }
    }

    fn copy_table(
        &mut self,
        node: &Node,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = table_at(node, backend);
        data_transfer::copy_to(from, &self.sources, Self::relist(cx), window, cx);
    }

    /// Lists again a schema that something was added to.
    fn relist(cx: &mut Context<Self>) -> impl Fn(SourceKey, String, &mut App) + 'static + use<> {
        let explorer = cx.weak_entity();
        move |source, schema, cx| {
            // The explorer is gone only while the window closes.
            let _ = explorer.update(cx, |explorer, cx| {
                explorer.list_schema(source, schema, cx);
            });
        }
    }

    /// Opens the dialog that shows the command's statement.
    fn confirm(
        &mut self,
        command: &'static Command,
        node: &Node,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = object_action(command, node) else {
            return;
        };
        let (engine, source) = (backend.engine(), node.source);
        let production = production::is_production(&backend.source_name(), cx);
        let view =
            cx.new(|cx| ConfirmView::new(action, &node.name, engine, production, window, cx));
        let title = SharedString::from(command.title());
        let dialog = open_dialog(title, &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &ConfirmEvent, window, cx| match event {
                ConfirmEvent::Stop => backend.stop_action(),
                ConfirmEvent::Run => {
                    // The button is disabled while there is no statement to run.
                    if let Some((action, confirmation)) = view.read(cx).confirmed() {
                        let changed = changed_schema(action).map(str::to_owned);
                        let answer = backend.run_action(confirmation);
                        let changed = (source, changed);
                        this.await_action(answer, view.clone(), dialog, changed, window, cx);
                    }
                }
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
    }

    /// Closes the dialog and lists again what the statement `changed` in its source: a
    /// schema's objects, or the schemas. A failure stays in the dialog.
    pub(super) fn await_action<V: DialogBody>(
        &mut self,
        answer: impl Future<Output = Result<(), String>> + 'static,
        view: Entity<V>,
        dialog: DialogId,
        changed: (SourceKey, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    match changed {
                        (source, Some(schema)) => this.list_schema(source, schema, cx),
                        (source, None) => this.list_schemas(source, cx),
                    }
                }
                Err(error) => view.update(cx, |view, cx| view.failed(error, cx)),
            })
        })
        .detach();
    }
}

fn table_at(node: &Node, source: Backend) -> TableAt {
    TableAt {
        source,
        table: TableId {
            schema: node.schema.clone(),
            table: node.name.clone(),
        },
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

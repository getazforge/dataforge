//! What the palette lists for a query, and how each row looks. The core finds and
//! orders everything.

use df_core::ObjectKind;
use df_core::commands::{self, Command, Menu};
use df_core::keymap::{Action, Keymap, Shortcut};
use gpui_kit::component::command::CommandItem;
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::*;

use crate::console::{self, ConsoleCommand};
use crate::editor_area::{PaneCommand, PanesAvailable};
use crate::explorer::{ExplorerPanel, Node, object_icon, runs_on_database};
use crate::focus::{EditCommand, Takes};
use crate::grid::GridCommand;
use crate::layouts::{self, LayoutCommand};
use crate::popup;
use crate::tool_window::ToolWindow;

/// Starts a query that searches database objects instead of commands.
pub const OBJECTS_PREFIX: char = '@';

const MAX_OBJECTS: usize = 50;

/// A command of the application itself that it can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    Console(ConsoleCommand),
    New,
    Settings,
    DataSources,
    NewQueryFile,
    ToolWindow(ToolWindow),
    Sessions,
    CloseProject,
    Quit,
    About,
    FindObject,
    FindAction,
    MoveToFolder,
    Layout(LayoutCommand),
    Pane(PaneCommand),
    Grid(GridCommand),
    /// On what has the focus.
    Edit(EditCommand),
}

impl AppCommand {
    pub fn of(command: &Command) -> Option<Self> {
        [
            (Action::New, Self::New),
            (Action::Settings, Self::Settings),
            (Action::FindObject, Self::FindObject),
            (Action::FindAction, Self::FindAction),
            (Action::MoveToFolder, Self::MoveToFolder),
            (Action::Quit, Self::Quit),
        ]
        .into_iter()
        .find_map(|(action, app)| (command.id() == action.id()).then_some(app))
        .or_else(|| match command.id() {
            "close_project" => Some(Self::CloseProject),
            "new_query_file" => Some(Self::NewQueryFile),
            "sessions" => Some(Self::Sessions),
            "data_sources" => Some(Self::DataSources),
            "about" => Some(Self::About),
            _ => None,
        })
        .or_else(|| ToolWindow::of(command).map(Self::ToolWindow))
        .or_else(|| ConsoleCommand::of(command).map(Self::Console))
        .or_else(|| LayoutCommand::of(command).map(Self::Layout))
        .or_else(|| PaneCommand::of(command).map(Self::Pane))
        .or_else(|| GridCommand::of(command).map(Self::Grid))
        .or_else(|| EditCommand::of(command).map(Self::Edit))
    }
}

/// What commands can act on.
pub struct Targets<'a> {
    /// The explorer's selected object.
    pub node: Option<&'a Node>,
    pub explorer: &'a ExplorerPanel,
    pub available: Available,
}

/// What the application's own commands can run on, as it was when the palette opened.
#[derive(Clone, Copy)]
pub struct Available {
    pub console: console::Available,
    /// The explorer has a "+" to open.
    pub new: bool,
    pub layouts: layouts::Available,
    /// What the active tab takes.
    pub panes: PanesAvailable,
    /// Whether the project can be saved and listed again, which closing it needs.
    pub project: bool,
    /// What the view that had the focus takes.
    pub focus: Takes,
    /// Whether there is a place for query files.
    pub files: bool,
    /// Whether the explorer has a data source or a folder selected.
    pub movable: bool,
    /// Whether the explorer has a database selected that can be dumped.
    pub database: bool,
}

impl Targets<'_> {
    pub fn accept(&self, command: &Command) -> bool {
        if command.group().is_of_app() {
            AppCommand::of(command).is_some_and(|app| match app {
                AppCommand::Console(command) => self.available.console.accepts(command),
                AppCommand::New => self.available.new,
                AppCommand::Layout(command) => self.available.layouts.accepts(command),
                AppCommand::Pane(command) => self.available.panes.accepts(command),
                AppCommand::CloseProject => self.available.project,
                AppCommand::Grid(command) => self.available.focus.grid.accept(command),
                AppCommand::Edit(command) => self.available.focus.accept(command),
                AppCommand::NewQueryFile | AppCommand::ToolWindow(ToolWindow::Files) => {
                    self.available.files
                }
                AppCommand::MoveToFolder => self.available.movable,
                AppCommand::Settings
                | AppCommand::ToolWindow(_)
                | AppCommand::DataSources
                | AppCommand::Sessions
                | AppCommand::Quit
                | AppCommand::About
                | AppCommand::FindObject
                | AppCommand::FindAction => true,
            })
        } else {
            self.on_node(command)
                || self.on_name(command)
                || (self.available.database && runs_on_database(command))
        }
    }

    /// Whether the explorer's selected object takes `command`.
    pub fn on_node(&self, command: &Command) -> bool {
        self.node
            .is_some_and(|node| self.explorer.accepts(command, node))
    }

    /// Whether the name under the console's caret does.
    pub fn on_name(&self, command: &Command) -> bool {
        ConsoleCommand::of(command).is_some_and(|command| self.available.console.accepts(command))
    }
}

pub struct FoundCommand {
    pub command: &'static Command,
    shortcut: Option<Shortcut>,
    pub enabled: bool,
}

pub struct FoundObject {
    pub node: Node,
    /// The name of the data source it is on.
    source: SharedString,
}

pub enum Results {
    Commands(Vec<FoundCommand>),
    Objects(Vec<FoundObject>),
}

impl Results {
    pub fn search(query: &str, recent: &[&str], targets: &Targets, keymap: &Keymap) -> Self {
        match query.strip_prefix(OBJECTS_PREFIX) {
            Some(name) => {
                let explorer = targets.explorer;
                let found = explorer.index().search(name.trim(), MAX_OBJECTS);
                let found = found.into_iter().filter_map(|path| {
                    let node = Node::from(path);
                    // A source removed since is not searched any more.
                    let source = explorer.backend_of(&node)?.source_name().into();
                    Some(FoundObject { node, source })
                });
                Self::Objects(found.collect())
            }
            None => Self::Commands(
                commands::search(query, recent, keymap)
                    .into_iter()
                    .map(|found| FoundCommand {
                        enabled: targets.accept(found.command),
                        command: found.command,
                        shortcut: found.shortcut,
                    })
                    .collect(),
            ),
        }
    }

    /// One row for each result, in order.
    pub fn items(&self) -> Vec<CommandItem> {
        match self {
            Self::Commands(found) => {
                let menus = commands::main_menu();
                let item = |found| command_item(found, menu_of(found.command, &menus));
                found.iter().map(item).collect()
            }
            Self::Objects(found) => found.iter().map(object_item).collect(),
        }
    }
}

/// `menu` is the title of the main menu's that has the command.
fn command_item(found: &FoundCommand, menu: &'static str) -> CommandItem {
    let (command, keys) = (found.command, found.shortcut);
    CommandItem::new()
        .label(command.title())
        .disabled(!found.enabled)
        .child(move |_, cx| {
            popup::list_row(popup::command_icon(command).map(popup::list_icon))
                .child(command.title())
                .child(muted(menu, cx))
                .children(keys.map(|keys| div().ml_auto().child(popup::shortcut(keys, cx))))
        })
}

fn object_item(found: &FoundObject) -> CommandItem {
    let node = &found.node;
    let source = found.source.clone();
    let name = SharedString::from(node.name.clone());
    let schema = SharedString::from(node.schema.clone());
    let object = node.kind.clone();
    let kind = kind_name(&object);
    CommandItem::new()
        .label(format!("{name}, {schema}, {source}, {kind}"))
        .child(move |_, cx| {
            let (icon, color) = object_icon(&object, cx);
            popup::list_row(Some(popup::list_icon(icon).text_color(color)))
                .child(name.clone())
                .child(muted(schema.clone(), cx))
                .child(muted(format!("[{source}]"), cx))
                .child(muted(kind, cx).ml_auto())
        })
}

fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// The title of the main menu's that has `command`; empty if none does.
fn menu_of(command: &Command, menus: &[Menu]) -> &'static str {
    menus
        .iter()
        .find(|menu| {
            let mut commands = menu.sections.iter().flatten();
            commands.any(|listed| listed.id() == command.id())
        })
        .map_or("", |menu| menu.title)
}

pub fn kind_name(kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Schema => "schema",
        ObjectKind::Table => "table",
        ObjectKind::Partition { .. } => "partition",
        ObjectKind::View => "view",
        ObjectKind::MaterializedView => "materialized view",
        ObjectKind::Routine => "routine",
    }
}

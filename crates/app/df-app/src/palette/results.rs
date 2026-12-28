//! What the palette lists for a query, and how each row looks. The core finds and
//! orders everything.

use df_core::commands::{self, Command, Group};
use df_core::keymap::{Action, Chord, Keymap};
use df_core::{ObjectIndex, ObjectKind};
use df_driver_api::Engine;
use gpui_kit::component::command::CommandItem;
use gpui_kit::component::{ActiveTheme, Disableable, h_flex};
use gpui_kit::*;

use crate::explorer::{self, Node};
use crate::grid::RowCommand;
use crate::layouts::{self, LayoutCommand};

/// Starts a query that searches database objects instead of commands.
pub const OBJECTS_PREFIX: char = '@';

const MAX_OBJECTS: usize = 50;

/// A command of the application itself that it can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    Execute,
    ToggleLineComment,
    DuplicateLine,
    JoinLines,
    ToggleCase,
    Find,
    Replace,
    Settings,
    CloseProject,
    FindObject,
    FindAction,
    Layout(LayoutCommand),
    Rows(RowCommand),
}

impl AppCommand {
    pub fn of(command: &Command) -> Option<Self> {
        [
            (Action::Execute, Self::Execute),
            (Action::ToggleLineComment, Self::ToggleLineComment),
            (Action::DuplicateLine, Self::DuplicateLine),
            (Action::JoinLines, Self::JoinLines),
            (Action::ToggleCase, Self::ToggleCase),
            (Action::Find, Self::Find),
            (Action::Replace, Self::Replace),
            (Action::Settings, Self::Settings),
            (Action::FindObject, Self::FindObject),
            (Action::FindAction, Self::FindAction),
        ]
        .into_iter()
        .find_map(|(action, app)| (command.id() == action.id()).then_some(app))
        .or_else(|| (command.id() == "close_project").then_some(Self::CloseProject))
        .or_else(|| LayoutCommand::of(command).map(Self::Layout))
        .or_else(|| RowCommand::of(command).map(Self::Rows))
    }
}

/// What commands can act on.
pub struct Targets<'a> {
    /// The explorer's selected object.
    pub node: Option<&'a Node>,
    /// The engine of the explorer's data source.
    pub engine: Engine,
    pub available: Available,
}

/// What the application's own commands can run on, as it was when the palette opened.
#[derive(Clone, Copy)]
pub struct Available {
    pub console: bool,
    pub layouts: layouts::Available,
    /// Whether the project can be saved and listed again, which closing it needs.
    pub project: bool,
    /// The focus was in the grid of an open table.
    pub rows: bool,
}

impl Targets<'_> {
    pub fn accept(&self, command: &Command) -> bool {
        if command.group() == Group::App {
            AppCommand::of(command).is_some_and(|app| match app {
                AppCommand::Execute
                | AppCommand::ToggleLineComment
                | AppCommand::DuplicateLine
                | AppCommand::JoinLines
                | AppCommand::ToggleCase
                | AppCommand::Find
                | AppCommand::Replace => self.available.console,
                AppCommand::Layout(command) => self.available.layouts.accepts(command),
                AppCommand::CloseProject => self.available.project,
                AppCommand::Rows(_) => self.available.rows,
                AppCommand::Settings | AppCommand::FindObject | AppCommand::FindAction => true,
            })
        } else {
            self.node
                .is_some_and(|node| explorer::can_run(command, node, self.engine))
        }
    }
}

pub struct FoundCommand {
    pub command: &'static Command,
    chord: Option<Chord>,
    pub enabled: bool,
}

pub enum Results {
    Commands(Vec<FoundCommand>),
    Objects(Vec<Node>),
}

impl Results {
    pub fn search(query: &str, recent: &[&str], targets: &Targets, index: &ObjectIndex) -> Self {
        match query.strip_prefix(OBJECTS_PREFIX) {
            Some(name) => Self::Objects(
                index
                    .search(name.trim(), MAX_OBJECTS)
                    .into_iter()
                    .map(Node::from)
                    .collect(),
            ),
            None => Self::Commands(
                commands::search(query, recent, &Keymap::base())
                    .into_iter()
                    .map(|found| FoundCommand {
                        enabled: targets.accept(found.command),
                        command: found.command,
                        chord: found.chord,
                    })
                    .collect(),
            ),
        }
    }

    /// One row for each result, in order.
    pub fn items(&self) -> Vec<CommandItem> {
        match self {
            Self::Commands(found) => found.iter().map(command_item).collect(),
            Self::Objects(found) => found.iter().map(object_item).collect(),
        }
    }
}

fn command_item(found: &FoundCommand) -> CommandItem {
    let title = found.command.title();
    let chord = found
        .chord
        .map(|chord| SharedString::from(chord.to_string()));
    CommandItem::new()
        .label(title)
        .disabled(!found.enabled)
        .child(move |_, cx| command_row(title, chord.clone(), cx))
}

/// A command's title, with its shortcut at the far side.
pub fn command_row(title: &'static str, chord: Option<SharedString>, cx: &App) -> Div {
    h_flex()
        .flex_1()
        .gap_6()
        .justify_between()
        .child(title)
        .children(chord.map(|chord| {
            div()
                .id("chord")
                .aria_label(chord.clone())
                .test_support()
                .text_color(cx.theme().muted_foreground)
                .child(chord)
        }))
}

fn object_item(node: &Node) -> CommandItem {
    let name = SharedString::from(node.name.clone());
    let schema = SharedString::from(node.schema.clone());
    let kind = kind_name(&node.kind);
    CommandItem::new()
        .label(format!("{name}, {schema}, {kind}"))
        .child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            h_flex()
                .flex_1()
                .gap_2()
                .child(name.clone())
                .child(div().text_color(muted).child(schema.clone()))
                .child(div().ml_auto().text_color(muted).child(kind))
        })
}

fn kind_name(kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Schema => "schema",
        ObjectKind::Table => "table",
        ObjectKind::Partition { .. } => "partition",
        ObjectKind::View => "view",
        ObjectKind::MaterializedView => "materialized view",
        ObjectKind::Routine => "routine",
    }
}

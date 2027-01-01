//! Editing a cell in place: a text field, or the list of an enum's labels, and the
//! keys of the grid that open it, set NULL and submit.

use std::cell::Cell as Flag;
use std::rc::Rc;

use df_core::grid::documents::nested_json;
use df_driver_api::Engine;
use gpui_kit::component::command::CommandState;
use gpui_kit::component::input::{Cut, EditorState, InputEvent, InputState, Paste};
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::GridPanel;
use super::changes::Cell;
use super::commands;
use super::copy::CopySelection;
use super::delegate::GridDelegate;
use super::range::{ExtendDown, ExtendLeft, ExtendRight, ExtendUp};
use super::record;
use super::value;
use crate::shortcuts::bind_keystroke;

mod commit;
mod view;

actions!(grid, [EditCell, SetNull, SubmitChanges]);

/// The key context of the element around the table.
pub const CONTEXT: &str = "GridCells";

struct KeysBound;

impl Global for KeysBound {}

/// Binds the grid's keys, once for all grids.
pub fn bind_keys(cx: &mut App) {
    if cx.has_global::<KeysBound>() {
        return;
    }
    cx.set_global(KeysBound);
    cx.bind_keys([
        KeyBinding::new("enter", EditCell, Some(CONTEXT)),
        KeyBinding::new("f2", EditCell, Some(CONTEXT)),
        KeyBinding::new("shift-up", ExtendUp, Some(CONTEXT)),
        KeyBinding::new("shift-down", ExtendDown, Some(CONTEXT)),
        KeyBinding::new("shift-left", ExtendLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", ExtendRight, Some(CONTEXT)),
    ]);
    bind_keystroke("secondary-alt-n", SetNull, CONTEXT, cx);
    bind_keystroke("secondary-c", CopySelection, CONTEXT, cx);
    bind_keystroke("secondary-x", Cut, CONTEXT, cx);
    bind_keystroke("secondary-v", Paste, CONTEXT, cx);
    commands::bind_keys(cx);
    record::bind_keys(cx);
    value::bind_keys(cx);
}

#[derive(Clone)]
pub enum Field {
    Text(Entity<InputState>),
    /// An array or an object of a document, on several lines.
    Nested(Entity<EditorState>),
    /// An enum's labels, and whether the list was moved to the current one.
    Labels(Entity<CommandState>, Vec<String>, Rc<Flag<bool>>),
}

/// Where a cell can be edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Among the rows, whichever view shows them.
    Cells,
    /// In the record beside them.
    Record,
}

/// The open editor of one cell.
pub struct Editor {
    cell: Cell,
    surface: Surface,
    field: Field,
    /// The user typed in the text field.
    typed: bool,
    panel: WeakEntity<GridPanel>,
    _events: Option<Subscription>,
}

impl Editor {
    pub fn field(&self) -> &Field {
        &self.field
    }
}

/// The focus of the view the rows are in.
fn cells_focus(state: &TableState<GridDelegate>, cx: &App) -> FocusHandle {
    let view = state.delegate().view_focus.clone();
    view.unwrap_or_else(|| state.focus_handle(cx))
}

pub(super) fn focus_cells(state: &TableState<GridDelegate>, window: &mut Window, cx: &mut App) {
    cells_focus(state, cx).focus(window, cx);
}

/// Where the focus goes after an edit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Where the user put it.
    Stay,
    /// Back to the cells, or to the record.
    Grid,
    /// Back there, on the next cell.
    Next,
}

impl GridPanel {
    /// Opens the editor of the selected cell, holding `typed` when typing opened it.
    pub fn open_editor(
        &mut self,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let surface = self.surface(window);
        let Some(cell) = self.editable(surface, cx) else {
            return;
        };
        let delegate = self.table.read(cx).delegate();
        if delegate.editor.is_some() {
            return;
        }
        let current = delegate.value_of(&cell);
        let labels = delegate.labels(cell.column).map(<[String]>::to_vec);
        let nested = current.as_deref().and_then(|text| {
            let column = delegate.schema.get(cell.column)?;
            nested_json(text, &column.type_name).filter(|_| delegate.engine == Engine::MongoDb)
        });
        let (field, events) = match labels {
            _ if let Some(json) = nested => {
                let input = cx.new(|cx| {
                    EditorState::new(window, cx)
                        .language("text")
                        .searchable(false)
                        .default_value(json)
                });
                let focus = input.focus_handle(cx);
                focus.focus(window, cx);
                let blur = cx.on_blur(&focus, window, |panel, window, cx| {
                    panel.commit_editor(Then::Stay, window, cx);
                });
                (Field::Nested(input), Some(blur))
            }
            Some(labels) => {
                let state = cx.new(|cx| CommandState::new(window, cx));
                if let Some(typed) = &typed {
                    state.update(cx, |state, cx| state.set_query(typed.clone(), window, cx));
                }
                state.focus_handle(cx).focus(window, cx);
                // Typing searches the list, so the current label is not preselected.
                let placed = Rc::new(Flag::new(typed.is_some()));
                (Field::Labels(state, labels, placed), None)
            }
            None => {
                let input = cx.new(|cx| InputState::new(window, cx));
                input.update(cx, |input, cx| {
                    input.set_value(current.unwrap_or_default(), window, cx);
                    input.select_all(window, cx);
                    if let Some(typed) = &typed {
                        input.replace(typed.clone(), window, cx);
                    }
                    input.focus(window, cx);
                });
                let events = cx.subscribe_in(&input, window, Self::edited);
                (Field::Text(input), Some(events))
            }
        };
        let editor = Editor {
            cell,
            surface,
            field,
            typed: typed.is_some(),
            panel: cx.weak_entity(),
            _events: events,
        };
        self.table.update(cx, |state, cx| {
            state.delegate_mut().editor = Some(editor);
            cx.notify();
        });
    }

    /// Where the keyboard is.
    pub(super) fn surface(&self, window: &Window) -> Surface {
        match &self.record {
            Some(record) if record.is_focused(window) => Surface::Record,
            _ => Surface::Cells,
        }
    }

    /// The selected cell, if it is on `surface` and can be edited now.
    pub(super) fn editable(&self, surface: Surface, cx: &App) -> Option<Cell> {
        let table = self.table.read(cx);
        let (row, position) = table.selected_cell()?;
        let shown = surface == Surface::Record || self.view.shows_cells_of(row, cx);
        table.delegate().editable(row, position).filter(|_| shown)
    }

    fn edited(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.table.update(cx, |state, _| {
                if let Some(editor) = &mut state.delegate_mut().editor {
                    editor.typed = true;
                }
            }),
            InputEvent::Blur => self.commit_editor(Then::Stay, window, cx),
            _ => {}
        }
    }

    pub fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().revert(cx);
        });
    }

    /// Opens the editor with a character typed on the selected cell.
    pub fn type_on_cell(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = &event.keystroke;
        let held = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
        let Some(typed) = keys.key_char.clone() else {
            return;
        };
        if held || typed.chars().any(char::is_control) {
            return;
        }
        // Keys typed in the editor or elsewhere pass through here too.
        let on_cells = cells_focus(self.table.read(cx), cx).is_focused(window);
        if !on_cells && self.surface(window) == Surface::Cells {
            return;
        }
        cx.stop_propagation();
        self.open_editor(Some(typed), window, cx);
    }
}

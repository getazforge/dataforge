//! The value panel in its grid: opening and closing it, how it was left, and the cell it
//! follows.

use df_core::grid::RowId;
use df_core::keymap::Action;
use df_core::value_panel::reads_parts;
use df_core::workspace::SavedDock;
use gpui_kit::assets::IconName;
use gpui_kit::component::Selectable;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::resizable::{ResizablePanelEvent, h_resizable, resizable_panel};
use gpui_kit::*;

use super::{Cell, Leave, ValuePane};
use crate::backend::{Backend, Place, ValueAt};
use crate::grid::GridPanel;
use crate::grid::column_menu::{Table, on_table};
use crate::grid::delegate::{GridDelegate, Source};
use crate::grid::editor::focus_cells;
use crate::icons::action_button;
use crate::popup::menu_item;
use crate::preferences;
use crate::project_store;
use crate::shortcuts::bind;

actions!(grid, [ShowValue, ToCells, ToNext, ToPrevious]);

const TITLE: &str = "Value panel";
const ICON: IconName = IconName::PanelRight;
pub(super) const CONTEXT: &str = "GridValue";
/// The text of the panel, which has keys of its own for the same strokes.
const TEXT: &str = "GridValue > Input";

/// How the panel is until the user leaves it another way.
const CLOSED: SavedDock = SavedDock {
    size: 360.,
    open: false,
};
/// The least width of the panel, and of the grid beside it.
const MIN_WIDTH: Pixels = px(200.);

pub(in crate::grid) fn bind_keys(cx: &mut App) {
    for context in [CONTEXT, TEXT] {
        bind(Action::ValuePanel, ShowValue, context, cx);
        cx.bind_keys([KeyBinding::new("escape", ToCells, Some(context))]);
    }
    // The text would take them to indent, which it cannot as it is only read.
    cx.bind_keys([
        KeyBinding::new("tab", ToNext, Some(TEXT)),
        KeyBinding::new("shift-tab", ToPrevious, Some(TEXT)),
    ]);
}

/// The command in the menu of a cell, which is selected for it.
pub(in crate::grid) fn value_entry(
    (row, position): (usize, usize),
    table: &Table,
    cx: &App,
) -> PopupMenuItem {
    let keys = preferences::keymap(cx).shortcut(Action::ValuePanel);
    let item = menu_item("value-panel", TITLE, Some(ICON), keys);
    on_table(item, table, move |table, _, cx| {
        table.update(cx, |state, cx| {
            state.set_selected_cell(row, position, cx);
            state.delegate_mut().show_value = true;
            cx.notify();
        });
    })
}

fn left(cx: &App) -> SavedDock {
    let saved = project_store::read(cx, |store, project| store.load_value_panel(project));
    saved.unwrap_or(CLOSED)
}

fn leave(panel: SavedDock, cx: &mut App) {
    project_store::write(cx, |store, project| store.save_value_panel(project, panel));
}

impl GridDelegate {
    /// Where the core can read the value of a cell again: a row of the table found by its
    /// primary key, whose value here is the server's.
    fn stored(&self, row: usize, column: usize) -> Option<(Backend, ValueAt)> {
        let (Source::Table(pages), Some(open)) = (&self.source, &self.table_name) else {
            return None;
        };
        let Place::Held(row) = self.place(row) else {
            return None;
        };
        let row = row as u64;
        let changed = pages.edit(row, column).is_some();
        if changed || self.key.is_empty() || !reads_parts(self.engine) {
            return None;
        }
        // A pending change of the key is not on the server yet.
        let values = pages.row(row)?;
        let key = self.key.iter().map(|name| {
            let column = self.schema.iter().position(|column| column.name == *name)?;
            Some((name.clone(), values.get(column)?.clone()?))
        });
        let at = ValueAt {
            schema: open.schema.clone(),
            table: open.table.clone(),
            row: RowId(key.collect::<Option<_>>()?),
            column: self.schema.get(column)?.name.clone(),
        };
        Some((self.backend.clone(), at))
    }
}

impl GridPanel {
    /// Opens the panel in a new grid if the last one was left open.
    pub(in crate::grid) fn restore_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = left(cx);
        if left.open {
            self.add_value(left, window, cx);
        }
    }

    fn add_value(&mut self, left: SavedDock, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.new(|cx| ValuePane::new(px(left.size), window, cx));
        let leaves = cx.subscribe_in(&pane, window, |this, _, leave, window, cx| {
            if matches!(leave, Leave::Close) {
                this.close_value(cx);
            }
            this.table
                .update(cx, |state, cx| focus_cells(state, window, cx));
        });
        let sizes = pane.read(cx).sizes.clone();
        let resized = cx.subscribe(&sizes, |_, sizes, _: &ResizablePanelEvent, cx| {
            if let Some(&width) = sizes.read(cx).sizes().get(1) {
                let size = f32::from(width);
                leave(SavedDock { size, open: true }, cx);
            }
        });
        self.value = Some((pane, [leaves, resized]));
    }

    /// Opens the panel on the selected cell, or on the first one on screen.
    pub(in crate::grid) fn open_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.value.is_some() {
            return;
        }
        let left = SavedDock {
            open: true,
            ..left(cx)
        };
        self.add_value(left, window, cx);
        leave(left, cx);
        self.table.update(cx, |state, cx| {
            let first = state.delegate().visible.start as usize;
            if state.selected_cell().is_none() && first < state.delegate().row_count() {
                state.set_selected_cell(first, 0, cx);
            }
        });
        self.drop_hidden_selection(cx);
        self.follow_value(window, cx);
        cx.notify();
    }

    fn close_value(&mut self, cx: &mut Context<Self>) {
        self.value = None;
        leave(
            SavedDock {
                open: false,
                ..left(cx)
            },
            cx,
        );
        cx.notify();
    }

    /// The shortcut in the cells: goes to the panel, opening it first if it is closed. There
    /// it closes it.
    pub(in crate::grid) fn show_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_value(window, cx);
        if let Some((pane, _)) = &self.value {
            pane.focus_handle(cx).focus(window, cx);
        }
    }

    pub(in crate::grid) fn value_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        action_button("value-toggle", ICON, TITLE, Action::ValuePanel, cx)
            .selected(self.value.is_some())
            .on_click(cx.listener(|this, _, window, cx| {
                match this.value {
                    Some(_) => this.close_value(cx),
                    None => this.open_value(window, cx),
                }
                this.table
                    .update(cx, |state, cx| focus_cells(state, window, cx));
            }))
    }

    /// Has the panel show the selected cell, if it does not yet.
    pub(in crate::grid) fn follow_value(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pane, _)) = &self.value else {
            return;
        };
        let table = self.table.read(cx);
        let delegate = table.delegate();
        let selected = table.selected_cell().and_then(|(row, position)| {
            let column = delegate.layout.source(position)?;
            // The table keeps its selection when fewer rows replace the ones it was made in.
            (row < delegate.row_count()).then_some((row, column))
        });
        let cell = selected.and_then(|(row, column)| {
            let info = delegate.schema.get(column)?;
            Some(Cell {
                at: (delegate.opened, row, column),
                column: info.name.clone().into(),
                type_name: info.type_name.clone(),
                engine: delegate.engine,
                shown: delegate.cell(row, column),
                stored: delegate.stored(row, column),
            })
        });
        let same = match &cell {
            Some(cell) => pane.read(cx).is_of(cell.at, &cell.shown),
            None => pane.read(cx).cell.is_none(),
        };
        if !same {
            pane.update(cx, |pane, cx| pane.show(cell, window, cx));
        }
    }

    /// `grid` with the panel at its right, if it is open.
    pub(in crate::grid) fn beside_value(&self, grid: Div, cx: &mut Context<Self>) -> AnyElement {
        let Some((pane, _)) = self.value.as_ref().filter(|_| self.has_columns(cx)) else {
            return grid.into_any_element();
        };
        let ValuePane { sizes, width, .. } = pane.read(cx);
        let panes = h_resizable("grid-value")
            .with_state(sizes)
            .child(
                resizable_panel()
                    .size_range(MIN_WIDTH..Pixels::MAX)
                    .child(grid.size_full()),
            )
            .child(
                resizable_panel()
                    .size(*width)
                    .size_range(MIN_WIDTH..Pixels::MAX)
                    .fixed()
                    .child(pane.clone()),
            );
        div().flex_1().min_h_0().child(panes).into_any_element()
    }
}

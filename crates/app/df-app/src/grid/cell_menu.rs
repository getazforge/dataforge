//! A cell's menu: copying its row, setting it to SQL, going to the rows tied to it and filtering by its value.
//! A right-click opens it, or the keyboard on the selected cell.

use df_core::grid::clauses::{Comparison, reads_back};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, ShowContextMenu};
use gpui_kit::component::table::{TableDelegate, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::cell_file::file_entries;
use super::clauses::{Ask, asks};
use super::column::Holds;
use super::column_menu::Table;
use super::delegate::GridDelegate;
use super::editor::{Surface, focus_cells};
use super::go_to_row::row_entry;
use super::range::selectable;
use super::related::related_entry;
use super::set_to_sql::set_entries;
use super::value::value_entry;
use super::views::{View, option};
use crate::popup::menu_icon;

const EQUALITY: [(Comparison, &str, &str); 2] = [
    (Comparison::Equal, "filter-equal", "Equal"),
    (Comparison::NotEqual, "filter-not-equal", "Not equal"),
];
const RANGE: [(Comparison, &str, &str); 2] = [
    (Comparison::Greater, "filter-greater", "Greater"),
    (Comparison::Less, "filter-less", "Less"),
];
const NULLS: [(Comparison, &str, &str); 2] = [
    (Comparison::IsNull, "filter-null", "Is null"),
    (Comparison::IsNotNull, "filter-not-null", "Is not null"),
];

impl GridDelegate {
    /// What the cell can be compared with, by the type of its column: the value it shows,
    /// and whether as equal and as greater or less. `None` for NULL and for a value whose
    /// text is not all there is of it.
    fn comparable(&self, row: usize, column: usize) -> Option<(&str, bool, bool)> {
        let value = self.value(row, column)?.as_deref()?;
        let type_name = &self.schema.get(column)?.type_name;
        let is = |names: &[&str]| {
            names
                .iter()
                .any(|name| type_name.eq_ignore_ascii_case(name))
        };
        let mysql = self.engine.speaks_mysql();
        let (equal, ranged) = match self.holds(column) {
            // MySQL widens a `float` to compare it, and then it equals no text of its own.
            Holds::Number => (!(mysql && is(&["float"])), true),
            Holds::Time => (true, true),
            // SQL Server compares its old text types with nothing.
            Holds::Text => (
                !(self.engine == Engine::SqlServer && is(&["text", "ntext"])),
                false,
            ),
            // MySQL's are bytes.
            Holds::Flag => (!(mysql && is(&["bit"])), false),
            Holds::Other => (self.labels(column).is_some(), false),
            Holds::Document | Holds::Bytes => (false, false),
        };
        let whole = self.look.shows_whole(value) && reads_back(self.engine, type_name, value);
        ((equal || ranged) && whole).then_some((value, equal, ranged))
    }
}

/// The cell of the column shown at `column`, as it can be selected. It opens the row's menu
/// too: the table keeps a right-click on a cell to itself, so its own row menu never hears it.
pub(super) fn with_menu(
    row: usize,
    column: usize,
    cell: Option<AnyElement>,
    delegate: &GridDelegate,
    cx: &mut Context<TableState<GridDelegate>>,
) -> impl IntoElement + use<> {
    let table = cx.weak_entity();
    let opened = delegate.cell_menu.as_ref();
    let opened = opened.filter(|(at, ..)| *at == (row, column));
    let menu = opened.map(|(_, menu, _)| {
        let menu = anchored()
            .snap_to_window_with_margin(px(8.))
            .child(menu.clone());
        // Over the rows below, and at the cell's lower edge.
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .child(deferred(menu).with_priority(1))
    });
    let cell = div()
        .id(SharedString::from(format!("cell-{row}-{column}")))
        .size_full()
        .children(cell)
        .children(menu);
    selectable(cell, (row, column), delegate, cx)
        .test_support()
        .context_menu(move |menu, window, cx| match table.upgrade() {
            Some(table) => fill(menu, (row, column), &table, window, cx),
            None => menu,
        })
}

fn fill(
    menu: PopupMenu,
    (row, position): (usize, usize),
    table: &Table,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = table.update(cx, |state, cx| {
        // Outlines the row the menu is about.
        state.set_right_clicked_row(Some(row), cx);
        state.delegate_mut().context_menu(row, menu, window, cx)
    });
    let delegate = table.read(cx).delegate();
    let menu = menu
        .separator()
        .item(value_entry((row, position), table, cx));
    let menu = set_entries(menu, (row, position), table, cx);
    let menu = file_entries(menu, (row, position), table, cx);
    let menu = match delegate.table_rows() {
        Some(_) => row_entry(menu.separator(), table, cx),
        None => menu,
    };
    let column = delegate.layout.source(position);
    let Some(column) = column.filter(|_| delegate.can_order()) else {
        return menu;
    };
    let compared = delegate.comparable(row, column);
    let (value, equal, ranged) = compared.unwrap_or_default();
    let value = value.to_owned();
    let offered: Vec<_> = [(equal, EQUALITY), (ranged, RANGE), (true, NULLS)]
        .into_iter()
        .filter_map(|(offered, entries)| offered.then_some(entries))
        .flatten()
        .collect();
    let icon = menu_icon(Some(IconName::Funnel));
    let menu = related_entry(menu, (row, column), table, window, cx);
    let table = table.clone();
    menu.submenu_with_icon(Some(icon), "Filter by", window, cx, move |menu, _, _| {
        offered.iter().fold(menu, |menu, &(comparison, id, title)| {
            let ask = Ask::Filter {
                column,
                comparison,
                value: value.clone(),
            };
            menu.item(asks(option(id, title), &table, ask))
        })
    })
}

impl GridPanel {
    /// Opens the selected cell's menu from the keyboard, where the cells are.
    pub(super) fn on_cell_menu(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        match self.view {
            View::Table | View::Transposed(_) => {
                let grid = grid.on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| {
                    this.open_cell_menu(window, cx);
                }));
                self.on_related(grid, cx)
            }
            View::Tree(_) | View::Text(_) => grid,
        }
    }

    fn open_cell_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.clone();
        let Some(at) = table.read(cx).selected_cell() else {
            return;
        };
        if self.surface(window) != Surface::Cells || table.read(cx).delegate().editor.is_some() {
            return;
        }
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            fill(menu, at, &table, window, cx)
        });
        self.show_at_cell(at, menu, window, cx);
    }

    /// Opens `menu` at the cell of the row and the position `at`, and gives the cells the
    /// focus back once it closes.
    pub(super) fn show_at_cell(
        &mut self,
        at: (usize, usize),
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
            let held = menu.focus_handle(cx).contains_focused(window, cx);
            this.table.update(cx, |state, cx| {
                state.delegate_mut().cell_menu = None;
                state.set_right_clicked_row(None, cx);
                // A press elsewhere has taken the focus there.
                if held || window.focused(cx).is_none() {
                    focus_cells(state, window, cx);
                }
                cx.notify();
            });
        });
        menu.focus_handle(cx).focus(window, cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().cell_menu = Some((at, menu, closed));
            cx.notify();
        });
    }
}

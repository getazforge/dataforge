//! The other ways to show the grid's rows: on their side, as a tree or as text. None
//! holds rows of its own. Each reads the grid's table, its layout and its pending
//! changes, selects there and has its cells drawn and edited there, so that switching
//! asks the server for nothing.

#[cfg(test)]
mod tests;
mod text;
mod transposed;
mod tree;

use df_core::settings::DATA_GRID;
use gpui_kit::assets::IconName;
use gpui_kit::base::actions::{SelectNextColumn, SelectPrevColumn};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::table::{
    DataTable, TableDelegate, TableEvent, TableSelection, TableState,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::*;

use super::delegate::GridDelegate;
use super::editor::{Then, focus_cells};
use super::look::row_height;
use super::navigate::reveal;
use super::rows::selected;
use super::{GridPanel, HEADER};
use crate::icons::icon_button;
use crate::palette::OpenSettings;
use crate::popup::after_menu;
use crate::{preferences, theme};
use text::TextView;
use transposed::Transposed;
use tree::Tree;

type Grid = Entity<TableState<GridDelegate>>;

/// How the rows are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Table,
    Tree,
    Text,
}

impl Mode {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Table, "view-table", "Table"),
        (Self::Tree, "view-tree", "Tree"),
        (Self::Text, "view-text", "Text"),
    ];

    fn icon(self) -> IconName {
        match self {
            Self::Table => IconName::Table2,
            Self::Tree => IconName::ListTree,
            Self::Text => IconName::TextAlignStart,
        }
    }
}

/// What shows the rows.
pub(super) enum View {
    /// The grid's own table.
    Table,
    Transposed(Linked<Transposed>),
    Tree(Linked<Tree>),
    Text(TextView),
}

impl View {
    /// Whether the cells of the row are on screen, or would be if scrolled to.
    pub fn shows_cells_of(&self, row: usize, cx: &App) -> bool {
        match self {
            Self::Table | Self::Transposed(_) => true,
            Self::Tree(tree) => tree.table.read(cx).delegate().is_expanded(row),
            Self::Text(_) => false,
        }
    }
}

/// A table that shows the grid's rows its own way.
pub(super) trait GridView: TableDelegate {
    fn grid(&self) -> &Grid;

    /// The grid's selection, as this table has it.
    fn here(&self, selection: TableSelection, cx: &App) -> TableSelection;

    /// A selection of this table, as the grid has it.
    fn there(&self, selection: TableSelection, cx: &App) -> TableSelection;

    /// Takes what changed in the grid; whether the table's columns did.
    fn follow(&mut self, cx: &App) -> bool;

    fn scroll_to(state: &mut TableState<Self>, row: usize, cx: &mut Context<TableState<Self>>);
}

/// A view's table and what has it select in the grid.
pub(super) struct Linked<V: GridView> {
    table: Entity<TableState<V>>,
    _selects: Subscription,
}

impl<V: GridView> Linked<V> {
    fn new(table: Entity<TableState<V>>, cx: &mut Context<GridPanel>) -> Self {
        let selects = cx.subscribe(&table, |_, table, event, cx| {
            if matches!(
                event,
                TableEvent::SelectRow(_)
                    | TableEvent::SelectColumn(_)
                    | TableEvent::SelectCell(..)
                    | TableEvent::ClearSelection
            ) {
                select_in_grid(&table, cx);
            }
        });
        Self {
            table,
            _selects: selects,
        }
    }

    /// Shows what the grid holds and has selected now, scrolled to the row `to`.
    fn follow(&self, to: Option<usize>, cx: &mut App) {
        self.table.update(cx, |state, cx| {
            if state.delegate_mut().follow(cx) {
                state.refresh(cx);
            }
            let selection = state.delegate().grid().read(cx).selection();
            let here = state.delegate().here(selection, cx);
            if state.selection() != here {
                state.set_selection(here, cx);
                if let TableSelection::Cell(row, _) | TableSelection::Row(row) = here {
                    state.scroll_to_row(row, cx);
                }
                if let TableSelection::Cell(_, column) | TableSelection::Column(column) = here {
                    state.scroll_to_col(column, cx);
                }
            }
            if let Some(row) = to {
                V::scroll_to(state, row, cx);
            }
            cx.notify();
        });
    }

    fn render(&self, cx: &App) -> AnyElement {
        data_table(&self.table, cx).into_any_element()
    }
}

/// The view selects first; the grid then has the other views and the commands follow.
fn select_in_grid<V: GridView>(table: &Entity<TableState<V>>, cx: &mut App) {
    let state = table.read(cx);
    let (delegate, selection) = (state.delegate(), state.selection());
    let grid = delegate.grid().clone();
    // Also the echo of a selection the grid made.
    if delegate.here(grid.read(cx).selection(), cx) != selection {
        let there = delegate.there(selection, cx);
        grid.update(cx, |state, cx| state.set_selection(there, cx));
    }
}

/// A table of the grid, as the settings have its rows.
fn data_table<D: TableDelegate>(table: &Entity<TableState<D>>, cx: &App) -> DataTable<D> {
    let settings = preferences::get(cx);
    DataTable::new(table)
        .with_size(row_height(settings))
        .header_row_height(theme::row_height(HEADER, cx))
        .stripe(settings.zebra_rows)
        .bordered(false)
}

impl GridPanel {
    /// Shows the same rows as `mode` says, from the ones on screen on.
    fn show_as(
        &mut self,
        mode: Mode,
        transposed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_editor(Then::Stay, window, cx);
        if self.table.read(cx).delegate().editor.is_some() {
            return;
        }
        (self.mode, self.transposed) = (mode, transposed);
        let grid = self.table.clone();
        let (view, focus) = match mode {
            Mode::Table if !transposed => (View::Table, None),
            Mode::Table => {
                let table = cx.new(|cx| Transposed::table(grid, window, cx));
                let focus = table.focus_handle(cx);
                (View::Transposed(Linked::new(table, cx)), Some(focus))
            }
            Mode::Tree => {
                let table = cx.new(|cx| Tree::table(grid, window, cx));
                let focus = table.focus_handle(cx);
                (View::Tree(Linked::new(table, cx)), Some(focus))
            }
            Mode::Text => {
                let text = TextView::new(transposed, window, cx);
                let focus = text.focus_handle(cx);
                (View::Text(text), Some(focus))
            }
        };
        self.view = view;
        self.drop_hidden_selection(cx);
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.view_focus = focus;
            let visible = delegate.visible.start as usize..delegate.visible.end as usize;
            let selected = selected(state.selection()).map(|(row, _)| row);
            let row = selected.filter(|row| visible.contains(row));
            reveal(state, row.unwrap_or(visible.start), cx);
            focus_cells(state, window, cx);
        });
        cx.notify();
    }

    /// Has the view on screen show what changed in the grid.
    pub(super) fn follow_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = self
            .table
            .update(cx, |state, _| state.delegate_mut().reveal.take());
        match &mut self.view {
            View::Table => {}
            View::Transposed(view) => view.follow(to, cx),
            View::Tree(view) => view.follow(to, cx),
            View::Text(text) => text.follow(&self.table, to, window, cx),
        }
    }

    pub(super) fn render_view(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.view {
            View::Table => data_table(&self.table, cx).into_any_element(),
            View::Transposed(view) => view.render(cx),
            View::Tree(view) => {
                let (open, close) = (view.table.clone(), view.table.clone());
                div()
                    .size_full()
                    // Ahead of the table, which would look for a column there.
                    .capture_action(move |_: &SelectNextColumn, _, cx| {
                        tree::expand_selected(&open, true, cx);
                    })
                    .capture_action(move |_: &SelectPrevColumn, _, cx| {
                        tree::expand_selected(&close, false, cx);
                    })
                    .child(view.render(cx))
                    .into_any_element()
            }
            View::Text(text) => text.render(cx),
        }
    }

    pub(super) fn views_control(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (mode, transposed) = (self.mode, self.transposed);
        let icon = Icon::new(mode.icon());
        // As the filter's and the columns' do, it says that the rows are not as they come.
        let icon = if mode == Mode::Table && !transposed {
            icon
        } else {
            icon.text_color(cx.theme().primary)
        };
        let panel = cx.weak_entity();
        icon_button("view-as", mode.icon(), "View as")
            .icon(icon)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let show = |mode, transposed| {
                    let panel = panel.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        // The panel is gone only with its window.
                        let _ = panel.update(cx, |panel, cx| {
                            panel.show_as(mode, transposed, window, cx);
                        });
                    }
                };
                let menu = Mode::ALL.into_iter().fold(menu, |menu, (to, id, title)| {
                    menu.item(
                        option(id, title)
                            .checked(to == mode)
                            .on_click(show(to, transposed)),
                    )
                });
                menu.separator()
                    .item(
                        option("view-transpose", "Transpose")
                            .checked(transposed)
                            // A tree has a line for each value whichever way it is read.
                            .disabled(mode == Mode::Tree)
                            .on_click(show(mode, !transposed)),
                    )
                    .separator()
                    .item(
                        option("grid-settings", "Settings").on_click(|_, window, cx| {
                            after_menu(window, cx, |window, cx| {
                                let open = OpenSettings(Some(DATA_GRID));
                                window.dispatch_action(Box::new(open), cx);
                            });
                        }),
                    )
            })
    }
}

/// An item of the menu with room for its check mark, which an icon would take.
pub(super) fn option(id: &'static str, title: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| div().id(id).test_support().child(title))
        .accessibility_label(title)
}

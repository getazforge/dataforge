//! The rows as a tree: a line for each with its values in short, and under it, once
//! expanded, a line for each column shown.

use std::collections::BTreeSet;
use std::ops::Range;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{Column, TableDelegate, TableSelection, TableState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Grid, GridView};
use crate::grid::column::{PADDING, heading};
use crate::grid::editor::Surface;
use crate::grid::gutter::TINT;
use crate::grid::look::in_cell_font;

const INDENT: Pixels = px(16.);
/// Characters after which a row's values in short stop: no screen shows as many.
const SUMMARY: usize = 400;

/// What a line of the tree shows, by the grid's row and the position of its column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Row(usize),
    Field(usize, usize),
}

impl Line {
    fn row(self) -> usize {
        match self {
            Self::Row(row) | Self::Field(row, _) => row,
        }
    }
}

pub(in crate::grid) struct Tree {
    grid: Grid,
    expanded: BTreeSet<usize>,
    /// The rows that `expanded` counts; others start collapsed.
    generation: u64,
}

impl Tree {
    pub fn table(
        grid: Grid,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> TableState<Self> {
        let generation = grid.read(cx).delegate().generation;
        let view = Self {
            grid,
            expanded: BTreeSet::new(),
            generation,
        };
        TableState::new(view, window, cx)
            .sortable(false)
            .col_selectable(false)
            .col_movable(false)
    }

    pub fn is_expanded(&self, row: usize) -> bool {
        self.expanded.contains(&row)
    }

    fn fields(&self, cx: &App) -> usize {
        self.grid.read(cx).delegate().layout.shown().len()
    }

    fn line(&self, ix: usize, cx: &App) -> Line {
        let fields = self.fields(cx);
        let mut before = 0;
        for &row in &self.expanded {
            let head = row + before;
            if ix <= head {
                break;
            }
            if ix <= head + fields {
                return Line::Field(row, ix - head - 1);
            }
            before += fields;
        }
        Line::Row(ix - before)
    }

    /// Where the line is; a field of a collapsed row is on the row's.
    fn index(&self, line: Line, cx: &App) -> usize {
        let row = line.row();
        let head = row + self.expanded.range(..row).count() * self.fields(cx);
        match line {
            Line::Field(_, position) if self.is_expanded(row) => head + 1 + position,
            _ => head,
        }
    }

    fn expand(&mut self, row: usize, expanded: bool, cx: &mut App) {
        let changed = if expanded {
            self.expanded.insert(row)
        } else {
            self.expanded.remove(&row)
        };
        if changed {
            // The lines after it moved, and the selection with them.
            self.grid.update(cx, |_, cx| cx.notify());
        }
    }

    fn row_name(&self, row: usize, cx: &mut Context<TableState<Self>>) -> impl IntoElement + use<> {
        let expanded = self.is_expanded(row);
        let icon = match expanded {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let color = self.grid.read(cx).delegate().number_color(row, cx);
        h_flex()
            .size_full()
            .px(PADDING)
            .gap_1()
            .child(
                div()
                    .id(("tree-toggle", row))
                    .test_support()
                    .child(Icon::new(icon).small())
                    .on_click(cx.listener(move |state, _, _, cx| {
                        state.delegate_mut().expand(row, !expanded, cx);
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(color)
                    .child((row + 1).to_string()),
            )
    }

    /// The row's values as its cells show them, each after its column's name.
    fn summary(&self, row: usize, cx: &App) -> String {
        let delegate = self.grid.read(cx).delegate();
        let mut summary = String::new();
        for &column in delegate.layout.shown() {
            let Some(name) = delegate.schema.get(column).map(|column| &column.name) else {
                continue;
            };
            if summary.len() > SUMMARY {
                break;
            }
            if !summary.is_empty() {
                summary.push_str(", ");
            }
            let value = delegate.line(column, &delegate.cell(row, column));
            summary.push_str(&format!("{name}: {value}"));
        }
        summary
    }
}

/// Expands or collapses the selected line's row.
pub(super) fn expand_selected(table: &Entity<TableState<Tree>>, expanded: bool, cx: &mut App) {
    cx.stop_propagation();
    table.update(cx, |state, cx| {
        if let Some(ix) = state.selected_row() {
            let row = state.delegate().line(ix, cx).row();
            state.delegate_mut().expand(row, expanded, cx);
        }
    });
}

impl GridView for Tree {
    fn grid(&self) -> &Grid {
        &self.grid
    }

    fn here(&self, selection: TableSelection, cx: &App) -> TableSelection {
        let line = match selection {
            TableSelection::Cell(row, position) => Line::Field(row, position),
            TableSelection::Row(row) => Line::Row(row),
            TableSelection::Column(_) | TableSelection::None => return TableSelection::None,
        };
        TableSelection::Row(self.index(line, cx))
    }

    fn there(&self, selection: TableSelection, cx: &App) -> TableSelection {
        let TableSelection::Row(ix) = selection else {
            return TableSelection::None;
        };
        match self.line(ix, cx) {
            Line::Row(row) => TableSelection::Row(row),
            Line::Field(row, position) => TableSelection::Cell(row, position),
        }
    }

    fn follow(&mut self, cx: &App) -> bool {
        let generation = self.grid.read(cx).delegate().generation;
        if self.generation != generation {
            self.generation = generation;
            self.expanded.clear();
        }
        false
    }

    fn scroll_to(state: &mut TableState<Self>, row: usize, cx: &mut Context<TableState<Self>>) {
        let ix = state.delegate().index(Line::Row(row), cx);
        state.scroll_to_row(ix, cx);
    }
}

impl TableDelegate for Tree {
    fn columns_count(&self, _: &App) -> usize {
        2
    }

    fn rows_count(&self, cx: &App) -> usize {
        let rows = self.grid.read(cx).delegate().row_count();
        rows + self.expanded.range(..rows).count() * self.fields(cx)
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("name", "Row").width(px(240.)),
            _ => Column::new("value", "Value").width(px(960.)),
        }
        .p_0()
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .px(PADDING)
            .text_sm()
            .child(self.column(col_ix, cx).name)
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let tr = div().id(("row", row_ix));
        // The table also draws empty rows down to its lower edge.
        if row_ix >= self.rows_count(cx) {
            return tr;
        }
        let row = self.line(row_ix, cx).row();
        let change = self.grid.read(cx).delegate().row_color(row, cx);
        tr.when_some(change, |tr, color| tr.bg(color.opacity(TINT)))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match (self.line(row_ix, cx), col_ix) {
            (Line::Row(row), 0) => self.row_name(row, cx).into_any_element(),
            (Line::Row(row), _) => in_cell_font(h_flex(), cx)
                .id(("tree-row", row))
                .test_support()
                .size_full()
                .px(PADDING)
                .text_color(cx.theme().muted_foreground)
                .child(div().min_w_0().truncate().child(self.summary(row, cx)))
                .into_any_element(),
            (Line::Field(row, position), _) => self.grid.update(cx, |state, cx| {
                let delegate = state.delegate();
                let Some(column) = delegate.layout.source(position) else {
                    return Empty.into_any_element();
                };
                if col_ix == 0 {
                    let name = heading(column, delegate, cx);
                    return div()
                        .size_full()
                        .pl(INDENT * 2.)
                        .children(name)
                        .into_any_element();
                }
                let shown = delegate.cell(row, column);
                delegate.render_cell(row, column, shown, Surface::Cells, window, cx)
            }),
        }
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let row = self.line(row_ix, cx).row();
        self.grid.update(cx, |state, cx| {
            state.delegate_mut().context_menu(row, menu, window, cx)
        })
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, cx: &App) -> String {
        let delegate = self.grid.read(cx).delegate();
        match (self.line(row_ix, cx), col_ix) {
            (Line::Row(row), 0) => (row + 1).to_string(),
            (Line::Row(row), _) => self.summary(row, cx),
            (Line::Field(_, position), 0) => delegate.column(position, cx).name.to_string(),
            (Line::Field(row, position), _) => delegate.cell_text(row, position, cx),
        }
    }

    fn has_more(&self, cx: &App) -> bool {
        self.grid.read(cx).delegate().has_more(cx)
    }

    fn load_more(&mut self, window: &mut Window, cx: &mut Context<TableState<Self>>) {
        self.grid
            .update(cx, |state, cx| state.delegate_mut().load_more(window, cx));
    }

    fn visible_rows_changed(
        &mut self,
        visible: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(last) = visible.end.checked_sub(1) else {
            return;
        };
        let rows = self.line(visible.start, cx).row()..self.line(last, cx).row() + 1;
        self.grid.update(cx, |state, cx| {
            state.delegate_mut().visible_rows_changed(rows, window, cx);
        });
    }
}

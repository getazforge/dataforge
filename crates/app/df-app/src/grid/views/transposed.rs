//! The grid on its side: a row for each column shown and a column for each row.

use std::ops::Range;

use gpui_kit::component::h_flex;
use gpui_kit::component::table::{Column, TableDelegate, TableSelection, TableState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Grid, GridView};
use crate::grid::column::{PADDING, needed_width};
use crate::grid::column_menu;
use crate::grid::gutter::TINT;

/// Before the rows comes the column of the names.
const NAMES: usize = 1;

pub(in crate::grid) struct Transposed {
    grid: Grid,
    /// The rows there are columns for.
    rows: usize,
    names_width: Pixels,
    /// Of every row: the widest of the grid's columns, for each crosses them all.
    width: Pixels,
}

impl Transposed {
    pub fn table(
        grid: Grid,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> TableState<Self> {
        let mut view = Self {
            grid,
            rows: 0,
            names_width: px(0.),
            width: px(0.),
        };
        view.follow(cx);
        TableState::new(view, window, cx)
            .cell_selectable(true)
            .sortable(false)
            .col_movable(false)
            .col_resizable(false)
    }
}

impl GridView for Transposed {
    fn grid(&self) -> &Grid {
        &self.grid
    }

    fn here(&self, selection: TableSelection, _: &App) -> TableSelection {
        match selection {
            TableSelection::Cell(row, position) => TableSelection::Cell(position, row + NAMES),
            TableSelection::Row(row) => TableSelection::Column(row + NAMES),
            TableSelection::Column(position) => TableSelection::Row(position),
            TableSelection::None => TableSelection::None,
        }
    }

    fn there(&self, selection: TableSelection, _: &App) -> TableSelection {
        let row = |column: usize| column.checked_sub(NAMES);
        match selection {
            TableSelection::Cell(position, column) => row(column)
                .map_or(TableSelection::Column(position), |row| {
                    TableSelection::Cell(row, position)
                }),
            TableSelection::Row(position) => TableSelection::Column(position),
            TableSelection::Column(column) => {
                row(column).map_or(TableSelection::None, TableSelection::Row)
            }
            TableSelection::None => TableSelection::None,
        }
    }

    fn follow(&mut self, cx: &App) -> bool {
        let delegate = self.grid.read(cx).delegate();
        let positions = 0..delegate.layout.shown().len();
        let widths = positions.filter_map(|at| Some(delegate.laid_column(at)?.width));
        let width = widths.fold(px(0.), Pixels::max);
        let sources = delegate.layout.shown().iter();
        let names = sources.filter_map(|&source| delegate.schema.get(source));
        let names_width = names
            .map(|column| needed_width(&column.name, 0, &delegate.look))
            .fold(px(0.), Pixels::max);
        let now = (delegate.row_count(), names_width, width);
        let changed = now != (self.rows, self.names_width, self.width);
        (self.rows, self.names_width, self.width) = now;
        changed
    }

    fn scroll_to(state: &mut TableState<Self>, row: usize, cx: &mut Context<TableState<Self>>) {
        state.scroll_to_col(row + NAMES, cx);
    }
}

impl TableDelegate for Transposed {
    fn columns_count(&self, _: &App) -> usize {
        self.rows + NAMES
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.grid.read(cx).delegate().layout.shown().len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix.checked_sub(NAMES) {
            Some(row) => Column::new(format!("r{row}"), (row + 1).to_string()).width(self.width),
            None => Column::new("names", "Column")
                .width(self.names_width)
                .fixed_left(),
        }
        .p_0()
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let delegate = self.grid.read(cx).delegate();
        let row = col_ix.checked_sub(NAMES);
        let change = row.and_then(|row| delegate.row_color(row, cx));
        h_flex()
            .size_full()
            .px(PADDING)
            .text_xs()
            .when_some(change, |th, color| th.bg(color.opacity(TINT)))
            .when_some(row, |th, row| {
                th.text_color(delegate.number_color(row, cx))
                    .child((row + 1).to_string())
            })
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.grid.update(cx, |state, cx| {
            let Some(row) = col_ix.checked_sub(NAMES) else {
                return column_menu::header(row_ix, state.delegate(), cx).into_any_element();
            };
            let change = state.delegate().row_color(row, cx);
            div()
                .size_full()
                .when_some(change, |td, color| td.bg(color.opacity(TINT)))
                .child(state.delegate_mut().render_td(row, row_ix, window, cx))
                .into_any_element()
        })
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, cx: &App) -> String {
        let delegate = self.grid.read(cx).delegate();
        match col_ix.checked_sub(NAMES) {
            Some(row) => delegate.cell_text(row, row_ix, cx),
            None => delegate.column(row_ix, cx).name.to_string(),
        }
    }

    /// The rows come in and go sideways here, and are read as they do.
    fn visible_columns_changed(
        &mut self,
        visible: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let near_end = visible.end + self.load_more_threshold() >= self.rows;
        self.grid.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            delegate.visible_rows_changed(visible, window, cx);
            if near_end && delegate.has_more(cx) {
                delegate.load_more(window, cx);
            }
        });
    }
}

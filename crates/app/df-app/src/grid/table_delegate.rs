//! What the table asks of the delegate: its columns, rows and cells, and the pages it
//! reads as the user scrolls.

use std::ops::Range;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::*;

use super::cell_menu;
use super::column_menu;
use super::copy;
use super::delegate::{GridDelegate, Source};
use super::editor::Surface;

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.layout.shown().len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.row_count()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.laid_column(col_ix).unwrap_or_default()
    }

    fn fit_column(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        self.content_width(col_ix)
    }

    fn render_header(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id("header").pl(self.gutter(cx))
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        self.numbered_row(row_ix, cx)
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        column_menu::header(col_ix, self, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let cell = self.layout.source(col_ix).map(|column| {
            let shown = self.cell(row_ix, column);
            self.render_cell(row_ix, column, shown, Surface::Cells, window, cx)
        });
        cell_menu::with_menu(row_ix, col_ix, cell, self, cx)
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        copy::row_menu(row_ix, self.engine, menu, cx)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let column = self.layout.source(col_ix);
        column.map_or_else(String::new, |column| {
            self.cell(row_ix, column).text().to_string()
        })
    }

    fn has_more(&self, _: &App) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.has_more())
            && !self.fetching
            && !self.read_failed
            && !self.applying
    }

    fn load_more(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) {
        // With a new row in sight, a page read would push it out of view.
        if let Source::Table(pages) = &self.source
            && (pages.inserted().is_empty() || self.visible.end <= pages.known_rows())
            && let Some(row) = pages.next_page()
        {
            self.fetch(row, cx);
        }
    }

    fn visible_rows_changed(
        &mut self,
        visible: Range<usize>,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let page = self.page_rows();
        self.visible = visible.start as u64..visible.end as u64;
        self.read_failed = false;
        if page != self.page_rows() {
            // The toolbar names the page; the table is being drawn, so it is told after.
            let table = cx.entity();
            cx.defer(move |cx| table.update(cx, |_, cx| cx.notify()));
        }
        self.fetch_missing(cx);
    }
}

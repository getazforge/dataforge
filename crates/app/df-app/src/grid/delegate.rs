//! What the grid shows: an open table read page by page through the
//! core, or a query's result. Every server round trip runs on the core thread; its
//! answer comes back in a GPUI task tagged with the generation that asked for it.

use std::ops::Range;

use df_driver_api::{Column as CoreColumn, Engine, Row, RowSet};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::*;

use super::copy;
use super::editor::Editor;
use super::pages::Pages;
use crate::backend::{Backend, PAGE_SIZE, Page};

/// Shown for a cell whose page is still being read.
const UNREAD: &str = "…";

#[derive(Debug)]
pub(super) enum Source {
    /// Nothing to show: before the first action, while opening, or after a failure.
    Empty,
    Table(Pages),
    /// The first rows of a query's result; the core reads at most 500 (P-04).
    Result(Vec<Row>),
}

/// The exact row count of the open table, for its current filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Unknown,
    Running,
    Total(u64),
}

/// The line above the grid.
#[derive(Clone, Debug)]
pub enum Status {
    Idle(String),
    Busy(String),
    Error(String),
}

pub struct GridDelegate {
    pub(super) backend: Backend,
    pub(super) engine: Engine,
    /// The open table's schema and name; a query's result has none.
    pub(super) table_name: Option<(String, String)>,
    pub(super) columns: Vec<Column>,
    /// The same columns as the core names and types them.
    pub(super) schema: Vec<CoreColumn>,
    pub(super) source: Source,
    /// Bumped whenever the source changes, so answers for an older one are dropped.
    pub(super) generation: u64,
    pub(super) fetching: bool,
    /// Bumped when pending changes are dropped or sent, so that pages read before
    /// are read again.
    pub(super) reads: u64,
    /// The last page read failed. The table asks for more rows at every frame, so it
    /// is told there are none until the user scrolls.
    read_failed: bool,
    /// A new filter is being read; the rows on screen are still the previous ones.
    pub(super) applying: bool,
    /// The generation that last replaced what is shown, unlike a new filter.
    pub opened: u64,
    pub count: Count,
    pub(super) visible: Range<u64>,
    /// Changes waiting to be submitted.
    pub pending: usize,
    /// Per column of the open table, the only values it accepts.
    pub(super) allowed: Vec<Option<Vec<String>>>,
    pub(super) editor: Option<Editor>,
    /// An edit, a submit or a revert waits for its answer; one at a time, so that
    /// they reach the core in order.
    pub(super) writing: bool,
    /// Submit was asked for while an edit was on its way.
    pub(super) submit_next: bool,
    pub title: String,
    pub status: Status,
}

impl GridDelegate {
    pub fn new(backend: Backend, engine: Engine) -> Self {
        Self {
            backend,
            engine,
            table_name: None,
            columns: Vec::new(),
            schema: Vec::new(),
            source: Source::Empty,
            generation: 0,
            fetching: false,
            reads: 0,
            read_failed: false,
            applying: false,
            opened: 0,
            count: Count::Unknown,
            visible: 0..0,
            pending: 0,
            allowed: Vec::new(),
            editor: None,
            writing: false,
            submit_next: false,
            title: String::new(),
            status: Status::Idle(String::new()),
        }
    }

    /// Rows of the open table held in memory, how many were read so far, and whether
    /// the server has more.
    pub fn table_rows(&self) -> Option<(usize, u64, bool)> {
        match &self.source {
            Source::Table(pages) => Some((pages.held_rows(), pages.known_rows(), pages.has_more())),
            _ => None,
        }
    }

    /// Shows `schema.table`: its first page now, later pages as the user scrolls.
    pub fn open_table(&mut self, schema: &str, table: &str, cx: &mut Context<TableState<Self>>) {
        let answer = self.backend.open_table(schema, table);
        let generation = self.reset(format!("{schema}.{table}"), "opening");
        self.table_name = Some((schema.to_owned(), table.to_owned()));
        cx.spawn(async move |state, cx| {
            let window = answer.await;
            state.update(cx, |state, cx| {
                state.delegate_mut().opened(generation, window);
                state.refresh(cx);
                state.scroll_to_row(0, cx);
            })
        })
        .detach();
    }

    pub fn is_applying(&self) -> bool {
        self.applying
    }

    /// Filters and sorts the open table and goes back to its first page; the rows stay
    /// until the server answers, and stay for good if it refuses.
    pub fn apply_filter(&mut self, filter: &str, order: &str, cx: &mut Context<TableState<Self>>) {
        // One at a time, so that the core's clauses are those of the rows on screen.
        if self.applying || self.writing || !matches!(self.source, Source::Table(_)) {
            return;
        }
        self.applying = true;
        if self.count == Count::Running {
            self.count = Count::Unknown;
        }
        self.status = Status::Busy("filtering".into());
        cx.notify();
        let answer = self.backend.apply_filter(filter, order);
        let generation = self.generation;
        cx.spawn(async move |state, cx| {
            let window = answer.await;
            state.update(cx, |state, cx| {
                let applied = window.is_ok();
                if state.delegate_mut().applied(generation, window) {
                    state.refresh(cx);
                    if applied {
                        state.scroll_to_row(0, cx);
                    }
                }
            })
        })
        .detach();
    }

    /// Whether the answer is for the table still shown.
    fn applied(&mut self, generation: u64, page: Result<Page, String>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.applying = false;
        match page {
            Ok(page) => {
                // Answers to reads of the previous filter are dropped from here on.
                self.generation += 1;
                self.fetching = false;
                self.read_failed = false;
                self.count = Count::Unknown;
                self.show_page(page);
            }
            Err(err) => self.status = Status::Error(err),
        }
        true
    }

    /// Shows the rows a console's run returned.
    pub fn show_result(&mut self, set: &RowSet) {
        self.reset(String::new(), "");
        self.columns = columns(&set.columns);
        self.schema = set.columns.clone();
        self.source = Source::Result(set.rows.clone());
        let more = if set.has_more {
            ", more on the server"
        } else {
            ""
        };
        self.status = Status::Idle(format!("{} rows{more}", set.rows.len()));
    }

    fn reset(&mut self, title: String, action: &str) -> u64 {
        self.generation += 1;
        self.opened = self.generation;
        self.fetching = false;
        self.read_failed = false;
        self.applying = false;
        self.count = Count::Unknown;
        self.pending = 0;
        self.editor = None;
        self.writing = false;
        self.submit_next = false;
        self.table_name = None;
        self.columns.clear();
        self.schema.clear();
        self.source = Source::Empty;
        self.title = title;
        self.status = Status::Busy(action.to_owned());
        self.generation
    }

    fn opened(&mut self, generation: u64, page: Result<Page, String>) {
        if generation != self.generation {
            return;
        }
        match page {
            Ok(page) => self.show_page(page),
            Err(err) => self.status = Status::Error(err),
        }
    }

    /// The first page of a table, replacing what was held.
    pub(super) fn show_page(&mut self, page: Page) {
        self.columns = columns(&page.window.columns);
        let (first, len) = (page.window.first_row, page.window.rows.len());
        self.schema = page.window.columns.clone();
        let mut pages = Pages::new(page.window, PAGE_SIZE);
        pages.set_edits(first, len, page.edits);
        self.source = Source::Table(pages);
        self.pending = page.pending;
        self.allowed = page.allowed;
        self.editor = None;
        self.status = Status::Idle(String::new());
    }

    /// Adds a page read while scrolling to the rows held.
    pub(super) fn hold_page(&mut self, page: Page) {
        if let Source::Table(pages) = &mut self.source {
            let (first, len) = (page.window.first_row, page.window.rows.len());
            pages.insert(page.window, self.visible.clone());
            pages.set_edits(first, len, page.edits);
            self.pending = page.pending;
        }
    }

    /// Reads the page holding the first visible row that is not held.
    fn fetch_missing(&mut self, cx: &mut Context<TableState<Self>>) {
        if let Source::Table(pages) = &self.source
            && let Some(row) = pages.missing(self.visible.clone())
        {
            self.fetch(row, cx);
        }
    }

    /// Moves the core's window to the 1-based `row`; one read at a time.
    fn fetch(&mut self, row: u64, cx: &mut Context<TableState<Self>>) {
        // The core would read the page under the new filter.
        if self.fetching || self.applying {
            return;
        }
        self.fetching = true;
        let answer = self.backend.goto_row(row);
        let sent = (self.generation, self.reads);
        cx.spawn(async move |state, cx| {
            let page = answer.await;
            state.update(cx, |state, cx| state.delegate_mut().fetched(sent, page, cx))
        })
        .detach();
    }

    fn fetched(
        &mut self,
        (generation, reads): (u64, u64),
        page: Result<Page, String>,
        cx: &mut Context<TableState<Self>>,
    ) {
        if generation != self.generation {
            return;
        }
        self.fetching = false;
        match page {
            Ok(page) => {
                if reads == self.reads {
                    self.hold_page(page);
                }
                // The user may have scrolled past this page while it was read.
                self.fetch_missing(cx);
            }
            Err(err) => {
                self.read_failed = true;
                self.status = Status::Error(err);
            }
        }
        cx.notify();
    }

    fn cell(&self, row: usize, col: usize) -> SharedString {
        let text = match &self.source {
            Source::Empty => None,
            Source::Table(pages) => match pages.value(row as u64, col) {
                Some(value) => Some(value),
                None => return UNREAD.into(),
            },
            Source::Result(rows) => rows.get(row).and_then(|cells| cells.get(col)),
        };
        match text {
            Some(value) => shown_value(value),
            None => SharedString::default(),
        }
    }
}

/// How a cell reads in the grid.
pub(super) fn shown_value(value: &Option<String>) -> SharedString {
    match value {
        Some(value) => value.clone().into(),
        None => "<null>".into(),
    }
}

fn columns(columns: &[CoreColumn]) -> Vec<Column> {
    columns
        .iter()
        .enumerate()
        .map(|(ix, column)| Column::new(format!("c{ix}"), column.name.clone()).width(px(140.)))
        .collect()
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        match &self.source {
            Source::Empty => 0,
            Source::Table(pages) => pages.known_rows() as usize,
            Source::Result(rows) => rows.len(),
        }
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns[col_ix].clone()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let cell = self.render_cell(row_ix, col_ix, self.cell(row_ix, col_ix), window, cx);
        copy::with_row_menu(row_ix, col_ix, cell, cx)
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        copy::row_menu(row_ix, menu, cx)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        self.cell(row_ix, col_ix).to_string()
    }

    fn has_more(&self, _: &App) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.has_more())
            && !self.fetching
            && !self.read_failed
            && !self.applying
    }

    fn load_more(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) {
        if let Source::Table(pages) = &self.source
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
        self.visible = visible.start as u64..visible.end as u64;
        self.read_failed = false;
        self.fetch_missing(cx);
    }
}

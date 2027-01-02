//! What the grid shows: an open table read page by page through the
//! core, or a query's result. Every server round trip runs on the core thread; its
//! answer comes back in a GPUI task tagged with the generation that asked for it.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_driver_api::{Column as CoreColumn, Engine, Row, RowSet};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{Column, TableState};
use gpui_kit::*;

use super::changes::Next;
use super::clauses::Ask;
use super::column::columns;
use super::editor::Editor;
use super::failed::FailedRow;
use super::look::Look;
use super::navigate::{Going, reveal};
use super::pages::Pages;
use super::range::Extent;
use super::switch::{Switch, TableName};
use crate::backend::{Backend, Page};
use crate::preferences;
use df_core::grid::Dml;
use df_core::grid::clauses::Order;
use df_core::grid::related::Relation;
use df_core::workspace::{ColumnLayout, SavedColumn};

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
    /// The open table, which is on `backend`; a query's result has none.
    pub(super) table_name: Option<TableName>,
    pub(super) columns: Vec<Column>,
    /// The same columns as the core names and types them.
    pub(super) schema: Vec<CoreColumn>,
    /// Which of them are shown, and where; see `layout`.
    pub(super) layout: ColumnLayout,
    /// The open table's primary key columns.
    pub(super) key: Vec<String>,
    /// The tables tied to the open one by a foreign key, from either end.
    pub(super) related: Vec<Relation>,
    /// Rows the core reads per page.
    pub(super) page_size: usize,
    /// The WHERE and ORDER BY of the rows on screen.
    pub(super) clauses: (String, String),
    /// What the ORDER BY field says; `None` where there is none to write.
    pub(super) order: Option<Order>,
    /// A change of the fields, until the panel has made it.
    pub(super) ask: Option<Ask>,
    /// The menu the keyboard opened, at the row and the position of its cell.
    pub(super) cell_menu: Option<((usize, usize), Entity<PopupMenu>, Subscription)>,
    /// Listens to the dialog that asks for an expression.
    pub(super) expression: Option<Subscription>,
    /// The move to rows that are not read yet.
    pub(super) going: Option<Going>,
    /// Set to stop the export that is running.
    pub(super) exporting: Option<Arc<AtomicBool>>,
    pub(super) source: Source,
    pub(super) look: Look,
    /// Bumped whenever the source changes, so answers for an older one are dropped.
    pub(super) generation: u64,
    pub(super) fetching: bool,
    /// Bumped when pending changes are dropped or sent, so that pages read before
    /// are read again.
    pub(super) reads: u64,
    /// How many pages were added to the rows held.
    pub(super) pages_held: u64,
    /// The last page read failed. The table asks for more rows at every frame, so it
    /// is told there are none until the user scrolls.
    pub(super) read_failed: bool,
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
    pub(super) extent: Extent,
    /// An edit, a submit or a revert waits for its answer; one at a time, so that
    /// they reach the core in order.
    pub(super) writing: bool,
    /// What was asked for while a change was on its way.
    pub(super) next: Option<Next>,
    /// The row the last submit stopped at.
    pub(super) failed: Option<FailedRow>,
    /// The statements to show, until the panel has opened them.
    pub(super) preview: Option<Vec<Dml>>,
    /// Listens to the header's menu while it is open.
    pub(super) header_menu: Option<Subscription>,
    /// Another table to ask about or to show, until the panel has done so.
    pub(super) switch: Option<Switch>,
    /// The value panel is to be opened, until the panel has done so.
    pub(super) show_value: bool,
    /// The row to scroll to, until the panel has told the view on screen.
    pub(super) reveal: Option<usize>,
    /// The focus of the view that shows the rows, when it is not the table.
    pub(super) view_focus: Option<FocusHandle>,
    /// The user ended the session of the open table.
    pub(super) disconnected: bool,
    pub status: Status,
}

impl GridDelegate {
    pub fn new(backend: Backend, look: Look) -> Self {
        Self {
            page_size: backend.page_size(),
            engine: backend.engine(),
            backend,
            table_name: None,
            columns: Vec::new(),
            schema: Vec::new(),
            layout: ColumnLayout::default(),
            key: Vec::new(),
            related: Vec::new(),
            clauses: Default::default(),
            order: None,
            ask: None,
            cell_menu: None,
            expression: None,
            going: None,
            exporting: None,
            source: Source::Empty,
            look,
            generation: 0,
            fetching: false,
            reads: 0,
            pages_held: 0,
            read_failed: false,
            applying: false,
            opened: 0,
            count: Count::Unknown,
            visible: 0..0,
            pending: 0,
            allowed: Vec::new(),
            editor: None,
            extent: Extent::default(),
            writing: false,
            next: None,
            failed: None,
            preview: None,
            header_menu: None,
            switch: None,
            show_value: false,
            reveal: None,
            view_focus: None,
            disconnected: false,
            status: Status::Idle(String::new()),
        }
    }

    /// Rows of the open table read so far, and whether the server has more.
    pub fn table_rows(&self) -> Option<(u64, bool)> {
        match &self.source {
            Source::Table(pages) => Some((pages.known_rows(), pages.has_more())),
            _ => None,
        }
    }

    /// Rows of the console's result on screen.
    pub(super) fn result_len(&self) -> Option<usize> {
        match &self.source {
            Source::Result(rows) => Some(rows.len()),
            _ => None,
        }
    }

    /// Goes on with another source.
    pub fn follow_source(&mut self, backend: &Backend) {
        if self.backend != *backend {
            self.stop_count();
            self.backend = backend.clone();
            self.engine = backend.engine();
        }
    }

    /// Shows a table: its first page now, later pages as the user scrolls.
    pub fn open_table(&mut self, to: &TableName, cx: &mut Context<TableState<Self>>) {
        self.follow_source(&to.source);
        let setting = preferences::get(cx).page_size as usize;
        self.page_size = self.backend.follow_page_size(setting);
        let answer = self.backend.open_table(&to.schema, &to.table);
        let generation = self.reset("opening");
        self.table_name = Some(to.clone());
        cx.spawn(async move |state, cx| {
            let window = answer.await;
            state.update(cx, |state, cx| {
                let saved = state.delegate().saved_columns(cx);
                state.delegate_mut().opened(generation, window, &saved, cx);
                state.refresh(cx);
                reveal(state, 0, cx);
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
        if !self.can_reload() {
            return;
        }
        self.applying = true;
        if self.count == Count::Running {
            self.count = Count::Unknown;
        }
        self.status = Status::Busy("filtering".into());
        cx.notify();
        let answer = self.backend.apply_filter(filter, order);
        let clauses = (filter.to_owned(), order.to_owned());
        let generation = self.generation;
        cx.spawn(async move |state, cx| {
            let window = answer.await;
            state.update(cx, |state, cx| {
                let applied = window.is_ok();
                if state.delegate_mut().applied(generation, window) {
                    state.refresh(cx);
                    if applied {
                        state.delegate_mut().clauses = clauses;
                        reveal(state, 0, cx);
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
                self.going = None;
                self.show_page(page);
            }
            Err(err) => self.status = Status::Error(err),
        }
        true
    }

    /// Shows the rows a console's run returned.
    pub fn show_result(&mut self, set: &RowSet) {
        self.reset("");
        self.columns = columns(&set.columns, set.rows.iter(), &self.look);
        self.schema = set.columns.clone();
        self.layout = ColumnLayout::new(self.schema.len());
        self.source = Source::Result(set.rows.clone());
        self.status = Status::Idle(if set.has_more {
            "more on the server".into()
        } else {
            String::new()
        });
    }

    /// The session of the open table ended: it has to be opened again.
    pub fn disconnected(&mut self) {
        let table = self.table_name.take();
        self.reset("");
        self.table_name = table;
        self.disconnected = true;
        self.status = Status::Error("Disconnected".into());
    }

    fn reset(&mut self, action: &str) -> u64 {
        self.generation += 1;
        self.opened = self.generation;
        self.fetching = false;
        self.read_failed = false;
        self.applying = false;
        self.count = Count::Unknown;
        self.pending = 0;
        self.editor = None;
        self.extent = Extent::default();
        self.writing = false;
        self.next = None;
        self.preview = None;
        self.switch = None;
        self.ask = None;
        self.cell_menu = None;
        self.disconnected = false;
        self.table_name = None;
        self.columns.clear();
        self.schema.clear();
        self.layout = ColumnLayout::default();
        self.key.clear();
        self.related.clear();
        self.clauses = Default::default();
        self.going = None;
        self.source = Source::Empty;
        self.status = Status::Busy(action.to_owned());
        self.generation
    }

    /// Shows the table's first page, its columns laid out as `saved`.
    fn opened(
        &mut self,
        generation: u64,
        page: Result<Page, String>,
        saved: &[SavedColumn],
        cx: &mut Context<TableState<Self>>,
    ) {
        if generation != self.generation {
            return;
        }
        match page {
            Ok(mut page) => {
                self.related = std::mem::take(&mut page.related);
                self.show_page(page);
                self.layout = ColumnLayout::of(saved, &self.names());
                self.read_referencing(cx);
            }
            Err(err) => self.status = Status::Error(err),
        }
    }

    /// The first page of a table, replacing what was held. The columns stay laid out as
    /// they were.
    pub(super) fn show_page(&mut self, page: Page) {
        let laid_out = self.layout.saved(&self.names());
        self.columns = columns(&page.window.columns, page.window.rows.iter(), &self.look);
        self.schema = page.window.columns.clone();
        self.layout = ColumnLayout::of(&laid_out, &self.names());
        let mut pages = Pages::new(page.window.clone(), self.page_size);
        pages.set_changes(&page);
        self.source = Source::Table(pages);
        self.pending = page.pending;
        self.allowed = page.allowed;
        self.key = page.key;
        self.editor = None;
        self.extent = Extent::default();
        self.status = Status::Idle(String::new());
    }
}

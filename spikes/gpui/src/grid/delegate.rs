//! What the grid shows: synthetic cells, an open table read page by page through the
//! core, or a query's result. Every server round trip runs on the core thread; its
//! answer comes back in a GPUI task tagged with the generation that asked for it.

use std::ops::Range;

use df_core::StatementResult;
use df_core::grid::Window as RowWindow;
use df_driver_api::{Column as CoreColumn, ExecOutcome, Row};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::*;

use super::pages::Pages;
use super::synthetic;
use crate::backend::{Backend, PAGE_SIZE};

/// Shown for a cell whose page is still being read.
const PENDING: &str = "…";

#[derive(Debug)]
enum Source {
    Synthetic,
    /// Nothing to show: before the first action, while opening, or after a failure.
    Empty,
    Table(Pages),
    /// The first rows of a query's result; the core reads at most 500 (P-04).
    Result(Vec<Row>),
}

/// The line above the grid.
#[derive(Clone, Debug)]
pub enum Status {
    Idle(String),
    Busy(String),
    Error(String),
}

pub struct GridDelegate {
    backend: Option<Backend>,
    columns: Vec<Column>,
    source: Source,
    /// Bumped whenever the source changes, so answers for an older one are dropped.
    generation: u64,
    fetching: bool,
    visible: Range<u64>,
    pub title: String,
    pub status: Status,
}

impl GridDelegate {
    pub fn synthetic() -> Self {
        Self {
            backend: None,
            columns: synthetic::columns(),
            source: Source::Synthetic,
            generation: 0,
            fetching: false,
            visible: 0..0,
            title: format!("orders ({} M rows)", synthetic::ROWS / 1_000_000),
            status: Status::Idle(String::new()),
        }
    }

    pub fn live(backend: Backend) -> Self {
        Self {
            backend: Some(backend),
            columns: Vec::new(),
            source: Source::Empty,
            title: "no table open".into(),
            status: Status::Idle("open a table from the explorer or run a statement".into()),
            ..Self::synthetic()
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Busy(..))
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
        let Some(backend) = &self.backend else {
            return;
        };
        let answer = backend.open_table(schema, table);
        let generation = self.reset(format!("{schema}.{table}"), "opening");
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

    /// Runs `sql` in the console's query tab and shows its last result.
    pub fn run(&mut self, sql: &str, cx: &mut Context<TableState<Self>>) {
        let Some(backend) = &self.backend else {
            return;
        };
        let answer = backend.run(sql);
        let generation = self.reset("console".into(), &format!("running {}", one_line(sql)));
        cx.spawn(async move |state, cx| {
            let results = answer.await;
            state.update(cx, |state, cx| {
                state.delegate_mut().ran(generation, results);
                state.refresh(cx);
                state.scroll_to_row(0, cx);
            })
        })
        .detach();
    }

    fn reset(&mut self, title: String, action: &str) -> u64 {
        self.generation += 1;
        self.fetching = false;
        self.columns.clear();
        self.source = Source::Empty;
        self.title = title;
        self.status = Status::Busy(action.to_owned());
        self.generation
    }

    fn opened(&mut self, generation: u64, window: Result<RowWindow, String>) {
        if generation != self.generation {
            return;
        }
        match window {
            Ok(window) => {
                self.columns = columns(&window.columns);
                self.source = Source::Table(Pages::new(window, PAGE_SIZE));
                self.status = Status::Idle(String::new());
            }
            Err(err) => self.status = Status::Error(err),
        }
    }

    fn ran(&mut self, generation: u64, results: Result<Vec<StatementResult>, String>) {
        if generation != self.generation {
            return;
        }
        let last = match results {
            Ok(mut results) => results.pop(),
            Err(err) => {
                self.status = Status::Error(err);
                return;
            }
        };
        let Some(StatementResult {
            outcome, elapsed, ..
        }) = last
        else {
            self.status = Status::Idle("no statement to run".into());
            return;
        };
        let seconds = elapsed.as_secs_f64();
        self.status = match outcome {
            Ok(ExecOutcome::Rows(set)) => {
                let more = if set.has_more {
                    ", more on the server"
                } else {
                    ""
                };
                let status = format!("first {} rows in {seconds:.2} s{more}", set.rows.len());
                self.columns = columns(&set.columns);
                self.source = Source::Result(set.rows);
                Status::Idle(status)
            }
            Ok(ExecOutcome::Command { rows_affected }) => {
                Status::Idle(format!("{rows_affected} rows affected in {seconds:.2} s"))
            }
            Err(err) => Status::Error(err.to_string()),
        };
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
        let Some(backend) = &self.backend else {
            return;
        };
        if self.fetching {
            return;
        }
        self.fetching = true;
        let answer = backend.goto_row(row);
        let generation = self.generation;
        cx.spawn(async move |state, cx| {
            let window = answer.await;
            state.update(cx, |state, cx| {
                state.delegate_mut().fetched(generation, window, cx)
            })
        })
        .detach();
    }

    fn fetched(
        &mut self,
        generation: u64,
        window: Result<RowWindow, String>,
        cx: &mut Context<TableState<Self>>,
    ) {
        if generation != self.generation {
            return;
        }
        self.fetching = false;
        match (window, &mut self.source) {
            (Ok(window), Source::Table(pages)) => {
                pages.insert(window, self.visible.clone());
                // The user may have scrolled past this page while it was read.
                self.fetch_missing(cx);
            }
            (Err(err), _) => self.status = Status::Error(err),
            (Ok(_), _) => {}
        }
        cx.notify();
    }

    fn cell(&self, row: usize, col: usize) -> SharedString {
        let text = match &self.source {
            Source::Synthetic => return synthetic::cell(row, col),
            Source::Empty => None,
            Source::Table(pages) => match pages.row(row as u64) {
                Some(cells) => cells.get(col),
                None => return PENDING.into(),
            },
            Source::Result(rows) => rows.get(row).and_then(|cells| cells.get(col)),
        };
        match text {
            Some(Some(value)) => value.clone().into(),
            Some(None) => "<null>".into(),
            None => SharedString::default(),
        }
    }
}

fn columns(columns: &[CoreColumn]) -> Vec<Column> {
    columns
        .iter()
        .enumerate()
        .map(|(ix, column)| Column::new(format!("c{ix}"), column.name.clone()).width(px(140.)))
        .collect()
}

fn one_line(sql: &str) -> String {
    let line = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(60) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        match &self.source {
            Source::Synthetic => synthetic::ROWS,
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
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.cell(row_ix, col_ix)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        self.cell(row_ix, col_ix).to_string()
    }

    fn has_more(&self, _: &App) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.has_more()) && !self.fetching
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
        self.fetch_missing(cx);
    }
}

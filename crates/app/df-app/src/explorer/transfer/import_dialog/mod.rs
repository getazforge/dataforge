//! The content of the "Import" dialog: how the file is read, its first rows, and which
//! column of the table takes each of the file's, or the new table made of them. It runs
//! nothing.

mod new_table;
mod view;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::import::{OnError, Sample};
use df_core::{Format, Problem, TableDraft};
use gpui_kit::component::input::InputState;
use gpui_kit::*;

use crate::backend::Backend;
use crate::dialog::DialogBody;
use crate::output::OutputPanel;
use crate::transfer;
use new_table::NewTable;

/// Import was pressed.
pub(super) struct ImportRequested;

/// Where a file's rows go, and where those refused are listed.
#[derive(Clone)]
pub(in crate::explorer) struct ImportInto {
    pub source: Backend,
    pub schema: String,
    /// `None` for a new one.
    pub table: Option<String>,
    pub output: Entity<OutputPanel>,
}

/// What is imported and how, once it is decided.
#[derive(Debug)]
pub(super) struct Reading {
    pub path: PathBuf,
    pub format: Format,
    pub header: bool,
    pub table: String,
    /// The table to create first.
    pub create: Option<Box<TableDraft>>,
    /// The table's column for each of the file's.
    pub columns: Vec<Option<String>>,
    pub on_error: OnError,
}

/// What the lower half shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Data,
    Sql,
}

pub(super) struct ImportView {
    path: PathBuf,
    into: ImportInto,
    format: Format,
    /// Of CSV and TSV: a described format has its own.
    header: bool,
    on_error: OnError,
    new: Option<NewTable>,
    /// The columns of a table that exists, once read.
    targets: Vec<String>,
    /// The one of them for each of the sample's.
    columns: Vec<Option<String>>,
    sample: Option<Sample>,
    tab: Tab,
    error: Option<SharedString>,
    changed: bool,
    /// Asking whether to lose what was changed.
    discarding: bool,
    /// Set to stop the import, while the table is not there yet to take its rows.
    running: Option<Arc<AtomicBool>>,
    _reading_table: Task<()>,
    reading_file: Task<()>,
}

impl EventEmitter<ImportRequested> for ImportView {}

impl ImportView {
    pub fn new(
        path: PathBuf,
        into: ImportInto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            format: Format::of_path(&path).unwrap_or(Format::Csv),
            path,
            into,
            header: true,
            on_error: OnError::default(),
            new: None,
            targets: Vec::new(),
            columns: Vec::new(),
            sample: None,
            tab: Tab::Data,
            error: None,
            changed: false,
            discarding: false,
            running: None,
            _reading_table: Task::ready(()),
            reading_file: Task::ready(()),
        };
        view._reading_table = match view.into.table.clone() {
            Some(table) => view.read_columns(&table, cx),
            None => {
                let name = view.path.file_stem().unwrap_or_default();
                let name = name.to_string_lossy().into_owned();
                view.new = Some(NewTable::new(&view.into, name, window, cx));
                view.read_names(cx)
            }
        };
        view.read_file(window, cx);
        view
    }

    fn read_columns(&self, table: &str, cx: &mut Context<Self>) -> Task<()> {
        let details = self.into.source.table_details(&self.into.schema, table);
        cx.spawn(async move |this, cx| {
            let details = details.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match details {
                    Ok(details) => {
                        let columns = details.columns.into_iter();
                        this.targets = columns.map(|column| column.name).collect();
                        this.match_columns();
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
    }

    /// Reads which names a new table cannot have.
    fn read_names(&self, cx: &mut Context<Self>) -> Task<()> {
        let objects = self.into.source.schema(&self.into.schema);
        cx.spawn(async move |this, cx| {
            let objects = objects.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match (objects, &mut this.new) {
                    (Ok(objects), Some(new)) => new.set_taken(&objects),
                    (Err(error), _) => this.error = Some(error.into()),
                    _ => {}
                }
                cx.notify();
            });
        })
    }

    fn read_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.sample = None;
        self.columns.clear();
        let path = self.path.clone();
        let format = self.format.clone();
        let sample = self.into.source.sample_file(path, format, self.header);
        self.reading_file = cx.spawn_in(window, async move |this, cx| {
            let sample = sample.await;
            // The view goes with its dialog.
            let _ = this.update_in(cx, |this, window, cx| {
                match sample {
                    Ok(sample) => {
                        if let Some(new) = &mut this.new {
                            new.set_columns(&sample.columns, window, cx);
                        }
                        this.sample = Some(sample);
                        this.match_columns();
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    pub fn choose_format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_none() {
            self.changed = true;
            self.format = format;
            self.read_file(window, cx);
        }
    }

    pub fn set_header(&mut self, header: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_none() {
            self.changed = true;
            self.header = header;
            self.read_file(window, cx);
        }
    }

    pub fn set_on_error(&mut self, on_error: OnError, cx: &mut Context<Self>) {
        if self.running.is_none() {
            self.changed = true;
            self.on_error = on_error;
            cx.notify();
        }
    }

    /// The form of the new table is another.
    fn edited(&mut self, cx: &mut Context<Self>) {
        self.changed = true;
        // A file that cannot be read stays so whatever the form says.
        if self.sample.is_some() {
            self.error = None;
        }
        if let Some(new) = &mut self.new {
            new.refused = None;
        }
        cx.notify();
    }

    /// Whether the file names its columns.
    fn is_named(&self) -> bool {
        match &self.format {
            Format::Delimited(format) => format.header,
            Format::Csv | Format::Tsv => self.header,
            _ => true,
        }
    }

    /// Pairs the columns once both sides are there: by name, or by position when the file
    /// has no names.
    fn match_columns(&mut self) {
        let Some(sample) = self.sample.as_ref().filter(|_| !self.targets.is_empty()) else {
            return;
        };
        let found: Vec<Option<String>> = if self.is_named() {
            let columns = sample.columns.iter();
            columns
                .map(|column| same_name(&column.name, &self.targets))
                .collect()
        } else {
            let positions = 0..sample.columns.len();
            positions.map(|ix| self.targets.get(ix).cloned()).collect()
        };
        self.columns = vec![None; found.len()];
        for (ix, target) in found.into_iter().enumerate() {
            // A name the file repeats goes to the first.
            if !self.columns.contains(&target) {
                self.columns[ix] = target;
            }
        }
    }

    /// Sends the file's column `ix` to `target`, which no other column fills then.
    pub fn choose_target(&mut self, ix: usize, target: Option<String>, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.changed = true;
        for column in &mut self.columns {
            if *column == target {
                *column = None;
            }
        }
        if let Some(column) = self.columns.get_mut(ix) {
            *column = target;
        }
        cx.notify();
    }

    pub fn into(&self) -> &ImportInto {
        &self.into
    }

    pub fn title(&self) -> String {
        let ImportInto { schema, table, .. } = &self.into;
        let file = transfer::file_name(&self.path);
        match table {
            Some(table) => format!("Import {file} into {schema}.{table}"),
            None => format!("Import {file} into {schema}"),
        }
    }

    /// What is asked about before it runs.
    pub fn question(&self, cx: &App) -> String {
        match &self.new {
            Some(new) => format!("{}.{}", self.title(), new.draft(cx).name),
            None => self.title(),
        }
    }

    /// `None` until some column has a target, and while something of a new table is wrong.
    pub fn reading(&self, cx: &App) -> Option<Reading> {
        self.sample.as_ref()?;
        let (table, create, columns) = match &self.new {
            Some(new) => {
                let draft = new.draft(cx);
                let wrong = new.problems(&draft).any();
                let name = draft.name.clone();
                (
                    name,
                    (!wrong).then(|| Some(Box::new(draft)))?,
                    new.columns(cx),
                )
            }
            None => (self.into.table.clone()?, None, self.columns.clone()),
        };
        columns.iter().any(Option::is_some).then(|| Reading {
            path: self.path.clone(),
            format: self.format.clone(),
            header: self.header,
            table,
            create,
            columns,
            on_error: self.on_error,
        })
    }

    /// Nothing can be edited while the server is asked for the table.
    pub fn set_running(&mut self, running: Option<Arc<AtomicBool>>, cx: &mut Context<Self>) {
        self.error = None;
        if let Some(new) = &mut self.new {
            new.lock(running.is_some(), cx);
        }
        self.running = running;
        cx.notify();
    }

    /// The import ended before the table was there, `refused` for a field of a new one.
    pub fn fail(
        &mut self,
        refused: Option<(Problem, String)>,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.set_running(None, cx);
        match (&mut self.new, refused) {
            (Some(new), Some((at, why))) => new.refused = Some((at, why.into())),
            _ => self.error = Some(error.into()),
        }
    }
}

/// The one of `targets` called `name`, or called so but for its case.
fn same_name(name: &str, targets: &[String]) -> Option<String> {
    let exact = targets.iter().find(|target| *target == name);
    let lower = name.to_lowercase();
    let same = || targets.iter().find(|target| target.to_lowercase() == lower);
    exact.or_else(same).cloned()
}

impl DialogBody for ImportView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        self.new.as_ref().map(|new| &new.name)
    }

    /// Stops what is running; with something changed the first Escape asks, and another
    /// goes back to it.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(cancel) = &self.running {
            cancel.store(true, Ordering::Relaxed);
            return false;
        }
        if !self.changed {
            return true;
        }
        self.discarding = !self.discarding;
        cx.notify();
        false
    }

    fn width() -> Option<Pixels> {
        Some(px(720.))
    }
}

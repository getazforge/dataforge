//! How the user laid out the columns of a table: their order, which are hidden or
//! pinned, and their widths. It is kept by column name, so that it outlives columns
//! added and dropped on the server.

use serde::{Deserialize, Serialize};

use super::{WorkspaceError, WorkspaceStore, file};

/// The range a loaded width is brought into: under the first a column cannot be
/// grabbed, and the second is past any screen.
const WIDTHS: (f32, f32) = (20., 4000.);

/// A table of a data source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableKey {
    pub data_source: String,
    pub schema: String,
    pub table: String,
}

/// A column as it is saved, in the order the user gave them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedColumn {
    pub name: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub pinned: bool,
    /// `None` until the user gives it one.
    #[serde(default)]
    pub width: Option<f32>,
}

/// The columns saved for one table.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct TableColumns {
    #[serde(flatten)]
    table: TableKey,
    columns: Vec<SavedColumn>,
}

/// How a column is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaidColumn {
    /// Its position among the server's columns, and so in a row's values.
    pub source: usize,
    pub hidden: bool,
    pub pinned: bool,
    pub width: Option<f32>,
}

impl LaidColumn {
    fn new(source: usize) -> Self {
        Self {
            source,
            hidden: false,
            pinned: false,
            width: None,
        }
    }
}

/// The layout of the columns on screen. It maps the position a column is shown at to
/// its position in the rows, its `source`. At least one column is always shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColumnLayout {
    /// Pinned columns keep their place here, for unpinning to give it back.
    columns: Vec<LaidColumn>,
    /// The sources of the columns shown, the pinned ones first.
    shown: Vec<usize>,
}

impl ColumnLayout {
    /// `count` columns as the server has them.
    pub fn new(count: usize) -> Self {
        Self::laid((0..count).map(LaidColumn::new).collect())
    }

    /// The saved layout over the columns the server has now. Columns it does not know
    /// come last, shown; those that are gone are left out.
    pub fn of(saved: &[SavedColumn], names: &[&str]) -> Self {
        let mut columns: Vec<LaidColumn> = Vec::with_capacity(names.len());
        for column in saved {
            let Some(source) = names.iter().position(|name| *name == column.name) else {
                continue;
            };
            if columns.iter().all(|laid| laid.source != source) {
                columns.push(LaidColumn {
                    source,
                    hidden: column.hidden,
                    pinned: column.pinned,
                    width: column.width.map(|width| width.clamp(WIDTHS.0, WIDTHS.1)),
                });
            }
        }
        for source in 0..names.len() {
            if columns.iter().all(|laid| laid.source != source) {
                columns.push(LaidColumn::new(source));
            }
        }
        let mut layout = Self::laid(columns);
        if layout.shown.is_empty() {
            layout.show_all();
        }
        layout
    }

    /// The layout by column name; nothing when it is the server's own.
    pub fn saved(&self, names: &[&str]) -> Vec<SavedColumn> {
        if self.is_default() {
            return Vec::new();
        }
        let named = |column: &LaidColumn| {
            Some(SavedColumn {
                name: (*names.get(column.source)?).to_owned(),
                hidden: column.hidden,
                pinned: column.pinned,
                width: column.width,
            })
        };
        self.columns.iter().filter_map(named).collect()
    }

    /// Whether every column is as the server has it.
    pub fn is_default(&self) -> bool {
        let mut columns = self.columns.iter().enumerate();
        columns.all(|(position, column)| *column == LaidColumn::new(position))
    }

    /// The sources of the columns shown, in the order they are.
    pub fn shown(&self) -> &[usize] {
        &self.shown
    }

    /// What is shown at `position`.
    pub fn source(&self, position: usize) -> Option<usize> {
        self.shown.get(position).copied()
    }

    /// Where the column is shown; `None` while it is hidden.
    pub fn position(&self, source: usize) -> Option<usize> {
        self.shown.iter().position(|shown| *shown == source)
    }

    /// Every column, the hidden ones in the place they would be shown at.
    pub fn columns(&self) -> impl Iterator<Item = &LaidColumn> {
        let of = |pinned| self.columns.iter().filter(move |c| c.pinned == pinned);
        of(true).chain(of(false))
    }

    pub fn column(&self, source: usize) -> Option<&LaidColumn> {
        self.columns.iter().find(|column| column.source == source)
    }

    /// Moves the column shown at `from` so that it is shown at `to`. Pinned columns
    /// stay before the others, so both are of the same kind.
    pub fn move_to(&mut self, from: usize, to: usize) {
        let place = |position| {
            let source = self.source(position)?;
            self.columns.iter().position(|c| c.source == source)
        };
        let (Some(from), Some(to)) = (place(from), place(to)) else {
            return;
        };
        if self.columns[from].pinned == self.columns[to].pinned {
            let column = self.columns.remove(from);
            self.columns.insert(to, column);
            self.follow();
        }
    }

    /// Shows or hides a column, unless it is the last one shown.
    pub fn set_hidden(&mut self, source: usize, hidden: bool) {
        if !hidden || self.shown != [source] {
            self.change(source, |column| column.hidden = hidden);
        }
    }

    /// Hides every other column.
    pub fn show_only(&mut self, source: usize) {
        if self.column(source).is_none() {
            return;
        }
        for column in &mut self.columns {
            column.hidden = column.source != source;
        }
        self.follow();
    }

    pub fn show_all(&mut self) {
        for column in &mut self.columns {
            column.hidden = false;
        }
        self.follow();
    }

    pub fn set_pinned(&mut self, source: usize, pinned: bool) {
        self.change(source, |column| column.pinned = pinned);
    }

    pub fn set_width(&mut self, source: usize, width: f32) {
        self.change(source, |column| column.width = Some(width));
    }

    fn laid(columns: Vec<LaidColumn>) -> Self {
        let mut layout = Self {
            columns,
            shown: Vec::new(),
        };
        layout.follow();
        layout
    }

    fn change(&mut self, source: usize, change: impl FnOnce(&mut LaidColumn)) {
        if let Some(column) = self.columns.iter_mut().find(|c| c.source == source) {
            change(column);
            self.follow();
        }
    }

    /// Brings `shown` up to date with the columns.
    fn follow(&mut self) {
        let shown = self.columns().filter(|column| !column.hidden);
        self.shown = shown.map(|column| column.source).collect();
    }
}

impl WorkspaceStore {
    /// Replaces how the table's columns are laid out, with the same care as
    /// [`Self::save`]. No columns forget the table.
    pub fn save_columns(
        &self,
        project: &str,
        table: &TableKey,
        columns: Vec<SavedColumn>,
    ) -> Result<(), WorkspaceError> {
        self.update(project, |file| {
            file.columns.retain(|saved| saved.table != *table);
            if !columns.is_empty() {
                file.columns.push(TableColumns {
                    table: table.clone(),
                    columns,
                });
            }
        })
    }

    /// How the table's columns were laid out; empty when they are the server's.
    pub fn load_columns(
        &self,
        project: &str,
        table: &TableKey,
    ) -> Result<Vec<SavedColumn>, WorkspaceError> {
        let file: file::WorkspaceFile = file::read(&file::path(&self.directory, project))?;
        let saved = file.columns.into_iter().find(|saved| saved.table == *table);
        Ok(saved.map_or_else(Vec::new, |saved| saved.columns))
    }
}

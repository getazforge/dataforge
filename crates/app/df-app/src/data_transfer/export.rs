//! "Export" on a table or a result: what is exported, and what runs once its dialog is
//! answered.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::export::{ExportOptions, to_insert, to_text, to_xlsx};
use df_core::{CoreError, Format};
use df_driver_api::{Engine, RowSet};
use gpui_kit::*;

use super::export_dialog::ExportView;
use crate::backend::{Backend, COPY_LIMIT, Export, ExportText, PREVIEW_ROWS, TableRows};
use crate::dialog::open_dialog;
use crate::transfer::{self, Transfer};

/// The rows to export.
#[derive(Clone)]
pub enum ExportSource {
    /// All a table has, as the server filters and sorts them.
    Table(Backend, TableRows),
    /// Those a console's result holds.
    Result(Engine, Arc<RowSet>),
}

pub enum Destination {
    File(PathBuf),
    Clipboard,
}

/// An export under way.
pub struct Exporting {
    /// Set to stop it.
    pub cancel: Arc<AtomicBool>,
    pub done: Task<()>,
}

impl ExportSource {
    pub(super) fn engine(&self) -> Engine {
        match self {
            Self::Table(source, _) => source.engine(),
            Self::Result(engine, _) => *engine,
        }
    }

    /// What the rows are of, as a file is named after it.
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Table(_, rows) => &rows.table,
            Self::Result(..) => "result",
        }
    }

    /// As the tabs name it.
    pub(super) fn label(&self) -> String {
        match self {
            Self::Table(source, TableRows { schema, table, .. }) => {
                format!("{schema}.{table} [{}]", source.source_name())
            }
            Self::Result(..) => "Result".to_owned(),
        }
    }

    pub(super) fn first_rows(&self, cx: &App) -> Task<Result<RowSet, String>> {
        match self {
            Self::Table(source, rows) => {
                let rows = source.sample_table(rows.clone());
                cx.spawn(async move |_| rows.await)
            }
            Self::Result(_, held) => Task::ready(Ok(RowSet {
                columns: held.columns.clone(),
                rows: held.rows.iter().take(PREVIEW_ROWS).cloned().collect(),
                has_more: held.rows.len() > PREVIEW_ROWS,
            })),
        }
    }

    /// `rows`, which are of this source, as a file of `format` has them.
    pub(super) fn text_of(&self, rows: &RowSet, format: Format) -> String {
        match self {
            Self::Table(_, of) => text_of(Some((&of.schema, &of.table)), rows, format),
            Self::Result(..) => text_of(None, rows, format),
        }
    }
}

/// `rows` of `table`, a schema and a name, or of none that is known.
fn text_of(table: Option<(&str, &str)>, rows: &RowSet, format: Format) -> String {
    let RowSet { columns, rows, .. } = rows;
    match format {
        Format::Insert(engine) => to_insert(engine, table, columns, rows),
        format => {
            let options = ExportOptions {
                format,
                header: true,
            };
            to_text(columns, rows, options)
        }
    }
}

/// Opens the dialog that chooses how `source` is exported; `run` gets its answer.
pub fn export(
    source: ExportSource,
    run: impl Fn(ExportSource, Format, Destination, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| ExportView::new(source, Box::new(run), window, cx));
    open_dialog("Export".into(), &view, window, cx);
}

pub fn start_export(
    source: ExportSource,
    format: Format,
    to: Destination,
    cx: &mut App,
) -> Exporting {
    let cancel = Arc::new(AtomicBool::new(false));
    let (transfer, what, written) = match to {
        Destination::File(path) => {
            let file = transfer::file_name(&path);
            let written = to_file(source, format, path, cancel.clone(), cx);
            (Transfer::Export, file, written)
        }
        Destination::Clipboard => {
            let what = format!("{} to the clipboard", source.name());
            let text = text(source, format, cancel.clone(), cx);
            let copied = cx.spawn(async move |cx| {
                let (text, rows) = text.await?;
                cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
                Ok(rows)
            });
            (Transfer::Clipboard, what, copied)
        }
    };
    let done = transfer::follow(transfer, what, cancel.clone(), written, cx);
    Exporting { cancel, done }
}

fn to_file(
    source: ExportSource,
    format: Format,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    cx: &App,
) -> Task<Result<u64, String>> {
    match source {
        ExportSource::Table(backend, rows) => {
            let written = backend.export_table(Export {
                rows,
                format,
                path,
                cancel,
            });
            cx.spawn(async move |_| written.await)
        }
        ExportSource::Result(_, held) => cx.background_spawn(async move {
            let bytes = match format {
                Format::Xlsx(engine) => {
                    to_xlsx(engine, &held.columns, &held.rows).map_err(|error| error.to_string())?
                }
                format => text_of(None, &held, format).into_bytes(),
            };
            write(&path, &bytes, &cancel).map_err(|error| error.to_string())?;
            Ok(held.rows.len() as u64)
        }),
    }
}

/// The rows as a text the clipboard has room for, and how many they are.
fn text(
    source: ExportSource,
    format: Format,
    cancel: Arc<AtomicBool>,
    cx: &App,
) -> Task<Result<(String, u64), String>> {
    match source {
        ExportSource::Table(backend, rows) => {
            let text = backend.export_text(ExportText {
                rows,
                format,
                cancel,
            });
            cx.spawn(async move |_| text.await)
        }
        ExportSource::Result(_, held) => cx.background_spawn(async move {
            let text = text_of(None, &held, format);
            if text.len() > COPY_LIMIT {
                return Err(CoreError::TooLargeToCopy(COPY_LIMIT / 1_000_000).to_string());
            }
            Ok((text, held.rows.len() as u64))
        }),
    }
}

/// Writes the file whole, or leaves none it has begun.
fn write(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> std::io::Result<()> {
    let stopped = || Err(std::io::Error::other("the export was stopped"));
    if cancel.load(Ordering::Relaxed) {
        return stopped();
    }
    let written = std::fs::File::create(path)?.write_all(bytes);
    if written.is_ok() && !cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    // Best effort: the error being returned matters more than a failed removal.
    let _ = std::fs::remove_file(path);
    written.and_then(|()| stopped())
}

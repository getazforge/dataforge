//! What moving a table's rows shares: the formats, the file, and what is told while it
//! runs and at its end.

mod form;
mod path_field;
mod refused_rows;
mod tool_output;

use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::import::ImportReport;
use df_core::{CoreError, Format};
use df_driver_api::Engine;
use gpui_kit::*;

use crate::notifications::{Level, Notice, notify};
use crate::{preferences, tasks};
pub use form::{PREVIEW_HEIGHT, dump_format_menu, format_menu, one_line, preview, preview_lines};
pub use path_field::{PathChanged, PathField, PathFor, Place};
pub use refused_rows::RefusedRows;
pub use tool_output::{Tool, ToolOutput, run_tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Export,
    Import,
    Copy,
    /// An export to the clipboard.
    Clipboard,
    /// With the engine's own tool.
    Dump,
    /// As [`Self::Dump`].
    Restore,
    /// A file into a cell.
    Load,
    /// A cell into a file.
    Save,
}

impl Transfer {
    /// Under way, done and failed.
    fn titles(self) -> [&'static str; 3] {
        match self {
            Self::Export => ["Export", "Exported", "Export failed"],
            Self::Import => ["Import", "Imported", "Import failed"],
            Self::Copy | Self::Clipboard => ["Copy", "Copied", "Copy failed"],
            Self::Dump => ["Dump", "Dumped", "Dump failed"],
            Self::Restore => ["Restore", "Restored", "Restore failed"],
            Self::Load => ["Load", "Loaded", "Load failed"],
            Self::Save => ["Save", "Saved", "Save failed"],
        }
    }

    /// `file` was written, read or copied whole.
    pub fn done(self, file: &str) -> Notice {
        let [_, done, _] = self.titles();
        Notice::new(Level::Success, format!("{done} {file}"))
    }

    pub fn failed(self, error: String) -> Notice {
        let [_, _, failed] = self.titles();
        Notice::new(Level::Error, failed).detail(error)
    }
}

/// What became of the rows of a transfer that went well.
pub struct Moved {
    pub stored: u64,
    pub refused: u64,
}

impl From<u64> for Moved {
    fn from(stored: u64) -> Self {
        Self { stored, refused: 0 }
    }
}

impl From<&ImportReport> for Moved {
    fn from(report: &ImportReport) -> Self {
        Self {
            stored: report.imported,
            refused: report.total_rejected,
        }
    }
}

impl fmt::Display for Moved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&row_count(self.stored))?;
        match self.refused {
            0 => Ok(()),
            refused => write!(f, " stored, {} refused", digits(refused)),
        }
    }
}

/// The formats an import offers, by name.
pub fn readable_formats(cx: &App) -> Vec<(SharedString, Format)> {
    let described = preferences::get(cx).csv_formats.iter();
    let described = described.map(|format| {
        (
            format.name.clone().into(),
            Format::Delimited(format.clone()),
        )
    });
    [("CSV".into(), Format::Csv), ("TSV".into(), Format::Tsv)]
        .into_iter()
        .chain(described)
        .chain([("JSON".into(), Format::Json)])
        .collect()
}

/// The formats an export offers, by name.
pub fn formats(engine: Engine, cx: &App) -> Vec<(SharedString, Format)> {
    let insert = (engine != Engine::MongoDb).then(|| ("SQL INSERT".into(), Format::Insert(engine)));
    readable_formats(cx)
        .into_iter()
        .chain([
            ("XLSX".into(), Format::Xlsx(engine)),
            ("Markdown".into(), Format::Markdown),
        ])
        .chain(insert)
        .collect()
}

/// Asks where to write a file, proposing `path`; `None` when there is nowhere to.
pub fn new_file(transfer: Transfer, path: &Path, cx: &mut App) -> Task<Option<PathBuf>> {
    let folder = path.parent().unwrap_or(path);
    let chosen = cx.prompt_for_new_path(folder, Some(&file_name(path)));
    chosen_in(transfer, cx, async move {
        match chosen.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Ok(None),
        }
    })
}

/// Asks which file to read.
pub fn existing_file(transfer: Transfer, cx: &mut App) -> Task<Option<PathBuf>> {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    chosen_in(transfer, cx, async move {
        match chosen.await {
            Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Ok(None),
        }
    })
}

/// The file chosen; a dialog that could not be shown is told about.
fn chosen_in(
    transfer: Transfer,
    cx: &mut App,
    chosen: impl Future<Output = Result<Option<PathBuf>, String>> + 'static,
) -> Task<Option<PathBuf>> {
    cx.spawn(async move |cx| {
        chosen.await.unwrap_or_else(|error| {
            cx.update(|cx| notify(transfer.failed(error), cx));
            None
        })
    })
}

/// Where a file named after `name` is proposed, without what a path gives a meaning to.
pub fn proposed_file(name: &str, extension: &str) -> PathBuf {
    let file = format!("{}.{extension}", name.replace(['/', '\\'], "_"));
    std::env::home_dir().unwrap_or_default().join(file)
}

pub fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Lists `rows`, the transfer of the file or table `file`, among the running tasks, whose Stop sets
/// `cancel`, and tells how it ended.
pub fn follow(
    transfer: Transfer,
    file: String,
    cancel: Arc<AtomicBool>,
    rows: impl Future<Output = Result<impl Into<Moved> + 'static, String>> + 'static,
    cx: &mut App,
) -> Task<()> {
    let [running, ..] = transfer.titles();
    let stop = cancel.clone();
    let rows = tasks::track(
        format!("{running} {file}"),
        move |_| stop.store(true, Ordering::Relaxed),
        rows,
        cx,
    );
    cx.spawn(async move |cx| {
        let notice = match rows.await {
            Ok(rows) => transfer.done(&file).detail(rows.into().to_string()),
            // What became of the target is said only when the core knows: a commit that
            // failed while stopping is told as the failure it is.
            Err(error)
                if [CoreError::CopyCancelled, CoreError::ImportCancelled]
                    .iter()
                    .any(|cancelled| cancelled.to_string() == error) =>
            {
                Notice::new(Level::Success, format!("{running} of {file} cancelled"))
                    .detail(row_count(0))
            }
            // The user asked for it to end.
            Err(_)
                if cancel.load(Ordering::Relaxed)
                    && matches!(transfer, Transfer::Export | Transfer::Clipboard) =>
            {
                return;
            }
            Err(error) => transfer.failed(error),
        };
        cx.update(|cx| notify(notice, cx));
    })
}

/// `1 row`, `1,234 rows`.
pub fn row_count(rows: u64) -> String {
    format!(
        "{} {}",
        digits(rows),
        if rows == 1 { "row" } else { "rows" }
    )
}

/// `1,234`.
fn digits(number: u64) -> String {
    let digits = number.to_string();
    let mut count = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            count.push(',');
        }
        count.push(digit);
    }
    count
}

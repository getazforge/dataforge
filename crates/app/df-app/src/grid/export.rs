//! Exporting to a file: every row of the open table, on the server's side of the
//! filter, or the rows a console's result holds.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::Format;
use df_driver_api::Engine;
use gpui_kit::*;

use super::GridPanel;
use super::delegate::{GridDelegate, Source, Status};
use crate::backend::Export;
use crate::notifications::{Level, Notice, notify};
use crate::{preferences, tasks};

/// The formats offered, by name.
pub(super) fn formats(engine: Engine, cx: &App) -> Vec<(SharedString, Format)> {
    let described = preferences::get(cx).csv_formats.iter();
    let described = described.map(|format| {
        (
            format.name.clone().into(),
            Format::Delimited(format.clone()),
        )
    });
    let insert = (engine != Engine::MongoDb).then(|| ("SQL INSERT".into(), Format::Insert(engine)));
    [("CSV".into(), Format::Csv), ("TSV".into(), Format::Tsv)]
        .into_iter()
        .chain(described)
        .chain([
            ("JSON".into(), Format::Json),
            ("Markdown".into(), Format::Markdown),
        ])
        .chain(insert)
        .collect()
}

impl GridDelegate {
    pub(super) fn can_export(&self) -> bool {
        let readable = match self.source {
            Source::Empty => false,
            // The fields of a whole collection are not known before it is read.
            Source::Table(_) => self.engine != Engine::MongoDb,
            Source::Result(_) => true,
        };
        self.exporting.is_none() && readable
    }

    pub(super) fn stop_export(&self) {
        if let Some(cancel) = &self.exporting {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl GridPanel {
    /// Asks for a file, then writes the rows to it.
    pub(super) fn export(&mut self, format: Format, cx: &mut Context<Self>) {
        let delegate = self.table.read(cx).delegate();
        let table = delegate.table_name.as_ref();
        let name = table.map_or("result", |open| &open.table);
        let name = format!("{name}.{}", format.extension());
        let folder = std::env::home_dir().unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        let shown = delegate.opened;
        cx.spawn(async move |panel, cx| {
            let chosen = match chosen.await {
                Ok(Ok(Some(path))) => Ok(path),
                Ok(Err(error)) => Err(error.to_string()),
                // Closed without a choice.
                Ok(Ok(None)) | Err(_) => return,
            };
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| {
                // Another table took the grid while the dialog was open.
                if panel.table.read(cx).delegate().opened != shown {
                    return;
                }
                match chosen {
                    Ok(path) => panel.export_to(path, format, cx),
                    Err(error) => notify(failed(error), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn export_to(&mut self, path: PathBuf, format: Format, cx: &mut Context<Self>) {
        let delegate = self.table.read(cx).delegate();
        if !delegate.can_export() {
            return;
        }
        let file = path.file_name().unwrap_or_default();
        let file = file.to_string_lossy().into_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let written = match delegate.table_shown() {
            Some(rows) => {
                let export = Export {
                    rows,
                    format,
                    path,
                    cancel: cancel.clone(),
                };
                let answer = delegate.backend.export_table(export);
                cx.spawn(async move |_, _| answer.await)
            }
            None => {
                let Some((text, rows)) = delegate.result_text(format) else {
                    return;
                };
                let cancel = cancel.clone();
                cx.background_spawn(async move {
                    write(&path, &text, &cancel).map_err(|error| error.to_string())?;
                    Ok(rows)
                })
            }
        };
        let stop = cancel.clone();
        let written = tasks::track(
            format!("Export {file}"),
            move |_| stop.store(true, Ordering::Relaxed),
            written,
            cx,
        );
        self.table.update(cx, |state, cx| {
            state.delegate_mut().exporting = Some(cancel.clone());
            cx.notify();
        });
        cx.spawn(async move |panel, cx| {
            let notice = match written.await {
                Ok(rows) => {
                    let notice = Notice::new(Level::Success, format!("Exported {file}"));
                    Some(notice.detail(row_count(rows)))
                }
                // The user asked for it to end.
                Err(_) if cancel.load(Ordering::Relaxed) => None,
                Err(error) => Some(failed(error)),
            };
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| {
                panel.table.update(cx, |state, cx| {
                    state.delegate_mut().exporting = None;
                    cx.notify();
                });
            });
            if let Some(notice) = notice {
                cx.update(|cx| notify(notice, cx));
            }
        })
        .detach();
    }

    pub(super) fn show_status(&self, status: Status, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().status = status;
            cx.notify();
        });
    }
}

fn failed(error: String) -> Notice {
    Notice::new(Level::Error, "Export failed").detail(error)
}

/// `1 row`, `1,234 rows`.
fn row_count(rows: u64) -> String {
    let digits = rows.to_string();
    let mut count = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            count.push(',');
        }
        count.push(digit);
    }
    format!("{count} {}", if rows == 1 { "row" } else { "rows" })
}

/// Writes the file whole, or leaves none it has begun.
fn write(path: &Path, text: &str, cancel: &AtomicBool) -> std::io::Result<()> {
    let stopped = || Err(std::io::Error::other("the export was stopped"));
    if cancel.load(Ordering::Relaxed) {
        return stopped();
    }
    let written = std::fs::File::create(path)?.write_all(text.as_bytes());
    if written.is_ok() && !cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    // Best effort: the error being returned matters more than a failed removal.
    let _ = std::fs::remove_file(path);
    written.and_then(|()| stopped())
}

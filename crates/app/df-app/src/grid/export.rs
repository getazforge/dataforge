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
use crate::transfer::{self, Transfer};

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
        let shown = delegate.opened;
        let chosen = transfer::new_file(&name, cx);
        cx.spawn(async move |panel, cx| {
            let Some(path) = chosen.await else {
                return;
            };
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| {
                // Another table took the grid while the dialog was open.
                if panel.table.read(cx).delegate().opened == shown {
                    panel.export_to(path, format, cx);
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
        let file = transfer::file_name(&path);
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
        self.table.update(cx, |state, cx| {
            state.delegate_mut().exporting = Some(cancel.clone());
            cx.notify();
        });
        let done = transfer::follow(Transfer::Export, file, cancel, written, cx);
        cx.spawn(async move |panel, cx| {
            done.await;
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| {
                panel.table.update(cx, |state, cx| {
                    state.delegate_mut().exporting = None;
                    cx.notify();
                });
            });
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

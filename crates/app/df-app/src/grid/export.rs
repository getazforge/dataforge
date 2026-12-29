//! Exporting to a file: every row of the open table, on the server's side of the
//! filter, or the rows a console's result holds.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::Format;
use df_driver_api::Engine;
use gpui_kit::*;

use super::GridPanel;
use super::delegate::{GridDelegate, Source, Status};
use crate::backend::Export;

/// The formats offered, by name.
pub(super) fn formats(engine: Engine) -> Vec<(&'static str, Format)> {
    let mut formats = vec![
        ("CSV", Format::Csv),
        ("TSV", Format::Tsv),
        ("JSON", Format::Json),
        ("Markdown", Format::Markdown),
    ];
    if engine != Engine::MongoDb {
        formats.push(("SQL INSERT", Format::Insert(engine)));
    }
    formats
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
        let name = table.map_or("result", |(_, table)| table);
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
                    Err(error) => panel.show_status(Status::Error(error), cx),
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
                cx.background_spawn(async move {
                    std::fs::write(path, text).map_err(|error| error.to_string())?;
                    Ok(rows)
                })
            }
        };
        self.table.update(cx, |state, cx| {
            state.delegate_mut().exporting = Some(cancel);
            cx.notify();
        });
        cx.spawn(async move |panel, cx| {
            let status = match written.await {
                Ok(rows) => Status::Idle(format!("{rows} rows exported")),
                Err(error) => Status::Error(error),
            };
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| {
                panel.table.update(cx, |state, _| {
                    state.delegate_mut().exporting = None;
                });
                panel.show_status(status, cx);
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

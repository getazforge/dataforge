//! Exporting every row of the open table, on the server's side of the filter, or the rows
//! a console's result holds.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use df_core::Format;
use df_driver_api::{Engine, RowSet};
use gpui_kit::*;

use super::GridPanel;
use super::delegate::{GridDelegate, Source, Status};
use crate::data_transfer::{self, Destination, ExportSource, Exporting, start_export};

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

    /// The rows an export writes: with every column as the server sent it.
    pub(super) fn exported(&self) -> Option<ExportSource> {
        if !self.can_export() {
            return None;
        }
        if let Source::Result(rows) = &self.source {
            let held = RowSet {
                columns: self.schema.clone(),
                rows: rows.clone(),
                has_more: false,
            };
            return Some(ExportSource::Result(self.engine, Arc::new(held)));
        }
        let rows = self.table_shown()?;
        Some(ExportSource::Table(self.backend.clone(), rows))
    }

    pub(super) fn stop_export(&self) {
        if let Some(cancel) = &self.exporting {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl GridPanel {
    /// Opens the dialog that chooses how the rows are exported.
    pub(super) fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.table.read(cx).delegate().exported() else {
            return;
        };
        let panel = cx.weak_entity();
        let run = move |source, format, to, cx: &mut App| {
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| panel.export_to(source, format, to, cx));
        };
        data_transfer::export(source, run, window, cx);
    }

    pub(super) fn export_to(
        &mut self,
        source: ExportSource,
        format: Format,
        to: Destination,
        cx: &mut Context<Self>,
    ) {
        let Exporting { cancel, done } = start_export(source, format, to, cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().exporting = Some(cancel);
            cx.notify();
        });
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

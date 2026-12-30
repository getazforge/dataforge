//! "Export" and "Import" on a table: every row to a file or the clipboard, or a file's rows
//! added to it.

mod import_dialog;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_driver_api::Engine;
use gpui_kit::*;

use super::model::Node;
use crate::backend::{Backend, Import, TableRows};
use crate::data_transfer::{self, ExportSource, TableAt, start_export};
use crate::dialog::open_dialog;
use crate::production::{self, Question};
use crate::transfer::{self, Transfer};
use import_dialog::{ImportView, Reading};

/// Whether the core imports into the engine's tables.
pub(super) fn can_import(engine: Engine) -> bool {
    matches!(
        engine,
        Engine::Postgres | Engine::Sqlite | Engine::SqlServer
    )
}

/// Asks how, then writes every row of `node`.
pub(super) fn export(node: &Node, source: Backend, window: &mut Window, cx: &mut App) {
    let rows = TableRows {
        schema: node.schema.clone(),
        table: node.name.clone(),
        ..TableRows::default()
    };
    let run = |source, format, to, cx: &mut App| start_export(source, format, to, cx).done.detach();
    data_transfer::export(ExportSource::Table(source, rows), run, window, cx);
}

/// Asks for a file, then how to add its rows to `into`.
pub(super) fn import(into: TableAt, window: &mut Window, cx: &mut App) {
    let chosen = transfer::existing_file(cx);
    window
        .spawn(cx, async move |cx| {
            if let Some(path) = chosen.await {
                // The window may be gone.
                let _ = cx.update(|window, cx| open_import(path, into, window, cx));
            }
        })
        .detach();
}

fn open_import(
    path: PathBuf,
    into: TableAt,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImportView> {
    let title = import_title(&path, &into);
    let view = cx.new(|cx| ImportView::new(path, into, Box::new(confirm_import), cx));
    open_dialog(title.into(), &view, window, cx);
    view
}

fn import_title(path: &Path, into: &TableAt) -> String {
    format!("Import {} into {}", transfer::file_name(path), into.name())
}

/// A production data source is asked about first.
fn confirm_import(
    path: PathBuf,
    into: &TableAt,
    reading: Reading,
    window: &mut Window,
    cx: &mut App,
) {
    let name = into.source.source_name();
    if !production::is_production(&name, cx) {
        return start_import(path, into, reading, cx);
    }
    let question = Question::production(&name, import_title(&path, into));
    let into = into.clone();
    let run = move |_: &mut Window, cx: &mut App| {
        start_import(path.clone(), &into, reading.clone(), cx);
    };
    production::ask(question, run, window, cx);
}

fn start_import(path: PathBuf, into: &TableAt, reading: Reading, cx: &mut App) {
    let cancel = Arc::new(AtomicBool::new(false));
    let file = transfer::file_name(&path);
    let imported = into.source.import_table(Import {
        table: into.table.clone(),
        path,
        format: reading.format,
        header: reading.header,
        columns: reading.columns,
        cancel: cancel.clone(),
    });
    transfer::follow(Transfer::Import, file, cancel, imported, cx).detach();
}

#[cfg(test)]
pub(super) mod tests;

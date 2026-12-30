//! "Export" and "Import" on a table: every row to a new file, or a file's rows added to it.

mod import_dialog;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::Format;
use df_driver_api::Engine;
use gpui_kit::*;

use super::model::Node;
use crate::backend::{Backend, Export, Import, TableRows};
use crate::data_transfer::TableAt;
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

/// Asks for a file, then writes the rows of `node` to it.
pub(super) fn export(node: &Node, source: Backend, format: Format, cx: &mut App) {
    let name = format!("{}.{}", node.name, format.extension());
    let chosen = transfer::new_file(&name, cx);
    let node = node.clone();
    cx.spawn(async move |cx| {
        if let Some(path) = chosen.await {
            cx.update(|cx| export_to(path, &node, &source, format, cx));
        }
    })
    .detach();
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

fn export_to(path: PathBuf, node: &Node, source: &Backend, format: Format, cx: &mut App) {
    let cancel = Arc::new(AtomicBool::new(false));
    let file = transfer::file_name(&path);
    let written = source.export_table(Export {
        rows: TableRows {
            schema: node.schema.clone(),
            table: node.name.clone(),
            ..TableRows::default()
        },
        format,
        path,
        cancel: cancel.clone(),
    });
    transfer::follow(Transfer::Export, file, cancel, written, cx).detach();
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

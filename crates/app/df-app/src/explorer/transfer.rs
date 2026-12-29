//! "Export" and "Import" on a table: every row to a new file, or a file's rows added to it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::Format;
use df_driver_api::Engine;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::{Backend, Export, Import, TableRows};
use crate::notifications::{Level, Notice, notify};
use crate::production::{self, Question};
use crate::transfer::{self, Transfer};

/// Whether the core imports into the engine's tables.
pub(super) fn can_import(engine: Engine) -> bool {
    matches!(
        engine,
        Engine::Postgres | Engine::Sqlite | Engine::SqlServer
    )
}

impl ExplorerPanel {
    /// Asks for a file, then writes the rows of `node` to it.
    pub(super) fn export(
        &mut self,
        node: &Node,
        source: Backend,
        format: Format,
        cx: &mut Context<Self>,
    ) {
        let name = format!("{}.{}", node.name, format.extension());
        let chosen = transfer::new_file(&name, cx);
        let node = node.clone();
        cx.spawn(async move |_, cx| {
            if let Some(path) = chosen.await {
                cx.update(|cx| export_to(path, &node, &source, format, cx));
            }
        })
        .detach();
    }

    /// Asks for a file, then adds its rows to the table of `node`.
    pub(super) fn import(
        &mut self,
        node: &Node,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = transfer::existing_file(cx);
        let node = node.clone();
        cx.spawn_in(window, async move |_, cx| {
            if let Some(path) = chosen.await {
                // The window may be gone.
                let _ = cx.update(|window, cx| import_from(path, &node, source, window, cx));
            }
        })
        .detach();
    }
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
fn import_from(path: PathBuf, node: &Node, source: Backend, window: &mut Window, cx: &mut App) {
    let file = transfer::file_name(&path);
    let Some(format) = format_of(&path) else {
        let notice = Notice::new(Level::Error, "Import failed");
        return notify(notice.detail(format!("{file} is not CSV, TSV or JSON")), cx);
    };
    let name = source.source_name();
    let what = format!("Import {file} into {}.{}", node.schema, node.name);
    let node = node.clone();
    let run = move |_: &mut Window, cx: &mut App| {
        start_import(path.clone(), format.clone(), &node, &source, cx);
    };
    if production::is_production(&name, cx) {
        production::ask(Question::production(&name, what), run, window, cx);
    } else {
        run(window, cx);
    }
}

fn start_import(path: PathBuf, format: Format, node: &Node, source: &Backend, cx: &mut App) {
    let cancel = Arc::new(AtomicBool::new(false));
    let file = transfer::file_name(&path);
    let imported = source.import_table(Import {
        schema: node.schema.clone(),
        table: node.name.clone(),
        path,
        format,
        cancel: cancel.clone(),
    });
    transfer::follow(Transfer::Import, file, cancel, imported, cx).detach();
}

/// By the file's extension.
fn format_of(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_str()?;
    let formats = [Format::Csv, Format::Tsv, Format::Json];
    formats
        .into_iter()
        .find(|format| format.extension().eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests;

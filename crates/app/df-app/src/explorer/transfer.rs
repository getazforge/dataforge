//! "Export" and "Import" on a table: every row to a new file, or a file's rows added to it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::Format;
use df_driver_api::Engine;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::{Export, Import, TableRows};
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
    pub(super) fn export(&mut self, node: &Node, format: Format, cx: &mut Context<Self>) {
        let name = format!("{}.{}", node.name, format.extension());
        let chosen = transfer::new_file(&name, cx);
        let node = node.clone();
        cx.spawn(async move |this, cx| {
            if let Some(path) = chosen.await {
                // The explorer is gone only with its window.
                let _ = this.update(cx, |this, cx| this.export_to(path, &node, format, cx));
            }
        })
        .detach();
    }

    pub(super) fn export_to(
        &self,
        path: PathBuf,
        node: &Node,
        format: Format,
        cx: &mut Context<Self>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        let file = transfer::file_name(&path);
        let written = self.backend.export_table(Export {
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

    /// Asks for a file, then adds its rows to the table of `node`.
    pub(super) fn import(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = transfer::existing_file(cx);
        let node = node.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = chosen.await {
                // The explorer is gone only with its window.
                let _ = this.update_in(cx, |this, window, cx| {
                    this.import_from(path, &node, window, cx);
                });
            }
        })
        .detach();
    }

    /// A production data source is asked about first.
    pub(super) fn import_from(
        &self,
        path: PathBuf,
        node: &Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = transfer::file_name(&path);
        let Some(format) = format_of(&path) else {
            let notice = Notice::new(Level::Error, "Import failed");
            return notify(notice.detail(format!("{file} is not CSV, TSV or JSON")), cx);
        };
        let source = self.backend.source_name();
        if !production::is_production(&source, cx) {
            return self.start_import(path, format, node, cx);
        }
        let what = format!("Import {file} into {}.{}", node.schema, node.name);
        let (this, node) = (cx.weak_entity(), node.clone());
        let run = move |_: &mut Window, cx: &mut App| {
            // The explorer is gone only with its window.
            let _ = this.update(cx, |this, cx| {
                this.start_import(path.clone(), format.clone(), &node, cx);
            });
        };
        production::ask(Question::production(&source, what), run, window, cx);
    }

    fn start_import(&self, path: PathBuf, format: Format, node: &Node, cx: &mut Context<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let file = transfer::file_name(&path);
        let imported = self.backend.import_table(Import {
            schema: node.schema.clone(),
            table: node.name.clone(),
            path,
            format,
            cancel: cancel.clone(),
        });
        transfer::follow(Transfer::Import, file, cancel, imported, cx).detach();
    }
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

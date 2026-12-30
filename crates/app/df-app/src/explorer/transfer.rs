//! "Export" and "Import" on a table: every row to a file or the clipboard, or a file's rows
//! added to it or to a new one.

mod import_dialog;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use df_core::transfer::TableId;
use df_driver_api::Engine;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::*;
use tokio::sync::oneshot;

use super::model::Node;
use crate::backend::{Backend, Import, SourceKey, TableRows};
use crate::data_transfer::{self, ExportSource, start_export};
use crate::dialog::open_dialog;
use crate::production::{self, Question};
use crate::transfer::{self, Transfer};
pub(super) use import_dialog::ImportInto;
use import_dialog::{ImportRequested, ImportView};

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

/// What is told once a table was created, so that the explorer can list its schema again.
type Created = Rc<dyn Fn(SourceKey, String, &mut App)>;

/// Asks for a file, then how to add its rows to `into`.
pub(super) fn import(into: ImportInto, created: Created, window: &mut Window, cx: &mut App) {
    let chosen = transfer::existing_file(cx);
    window
        .spawn(cx, async move |cx| {
            if let Some(path) = chosen.await {
                // The window may be gone.
                let _ = cx.update(|window, cx| open_import(path, into, created, window, cx));
            }
        })
        .detach();
}

fn open_import(
    path: PathBuf,
    into: ImportInto,
    created: Created,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImportView> {
    let view = cx.new(|cx| ImportView::new(path, into, window, cx));
    let title = view.read(cx).title();
    let dialog = open_dialog(title.into(), &view, window, cx);
    window
        .subscribe(&view, cx, move |view, _: &ImportRequested, window, cx| {
            confirm_import(&view, dialog, &created, window, cx);
        })
        .detach();
    view
}

/// A production data source is asked about first.
fn confirm_import(
    view: &Entity<ImportView>,
    dialog: DialogId,
    created: &Created,
    window: &mut Window,
    cx: &mut App,
) {
    let asked = view.read(cx);
    let name = asked.into().source.source_name();
    if !production::is_production(&name, cx) {
        return start_import(view, dialog, created.clone(), window, cx);
    }
    let question = Question::production(&name, asked.question(cx));
    let (view, created) = (view.clone(), created.clone());
    let run = move |window: &mut Window, cx: &mut App| {
        start_import(&view, dialog, created.clone(), window, cx);
    };
    production::ask(question, run, window, cx);
}

/// The dialog stays until the table is there to take the rows, to show what the server
/// refuses of a new one; the rows are then followed among the running tasks.
fn start_import(
    view: &Entity<ImportView>,
    dialog: DialogId,
    created: Created,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(reading) = view.read(cx).reading(cx) else {
        return;
    };
    let ImportInto { source, schema, .. } = view.read(cx).into().clone();
    let file = transfer::file_name(&reading.path);
    let is_new = reading.create.is_some();
    let cancel = Arc::new(AtomicBool::new(false));
    let (started, starting) = oneshot::channel();
    let imported = source.import_table(Import {
        table: TableId {
            schema: schema.clone(),
            table: reading.table,
        },
        path: reading.path,
        format: reading.format,
        header: reading.header,
        create: reading.create,
        columns: reading.columns,
        cancel: cancel.clone(),
        started,
    });
    view.update(cx, |view, cx| view.set_running(Some(cancel.clone()), cx));
    let view = view.clone();
    window
        .spawn(cx, async move |cx| {
            let refused = match starting.await {
                Ok(Ok(())) => {
                    // The window may be gone.
                    let _ = cx.update(|window, cx| {
                        window.close_dialog_by_id(dialog, cx);
                        let rows = cx.spawn(async move |cx| {
                            let rows = imported.await?;
                            if is_new {
                                cx.update(|cx| created(source.key(), schema, cx));
                            }
                            Ok(rows)
                        });
                        transfer::follow(Transfer::Import, file, cancel, rows, cx).detach();
                    });
                    return;
                }
                Ok(Err(refused)) => Some(refused),
                Err(_) => None,
            };
            let error = imported.await.err().unwrap_or_default();
            view.update(cx, |view, cx| view.fail(refused, error, cx));
        })
        .detach();
}

#[cfg(test)]
mod new_table_tests;
#[cfg(test)]
pub(super) mod tests;

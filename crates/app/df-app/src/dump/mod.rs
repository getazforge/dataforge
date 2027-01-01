//! "Dump" on a schema or a database, and "Restore" into one: their dialogs, and the tool
//! each starts.

mod dialog;
mod names;
mod restore;
#[cfg(test)]
mod tests;

use std::path::Path;

use df_core::dump::{DumpOptions, RestoreOptions, ToolRun};
use gpui_kit::*;
use tokio::sync::mpsc;

use crate::backend::{Backend, ToolJob, ToolRequest};
use crate::dialog::open_dialog;
use crate::output::OutputPanel;
use crate::transfer::{self, Tool, Transfer, run_tool};
use dialog::DumpView;
use restore::RestoreView;

/// What a dump can hold, and what it starts with.
pub struct DumpOf {
    pub source: Backend,
    /// The schemas of the database, or the databases of a server that has no other.
    pub schemas: Vec<String>,
    /// `None` for the whole database.
    pub schema: Option<String>,
}

/// Opens the dialog that dumps `of`; the tool's messages go to `output`.
pub fn open(of: DumpOf, output: Entity<OutputPanel>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let run = move |source: &Backend, options: DumpOptions, command_line, cx: &mut App| {
            let file = options.file.clone();
            let (messages, run) = start(source, ToolJob::Dump(options));
            let tool = tool(Transfer::Dump, &file, command_line, messages, run);
            run_tool(tool, &output, cx);
        };
        DumpView::new(of, Box::new(run), window, cx)
    });
    open_dialog("Dump".into(), &view, window, cx);
}

/// Opens the dialog that chooses what to restore into `database`, or another of `source`,
/// and hands it to `run`, which is to ask first.
pub fn open_restore(
    source: Backend,
    database: String,
    run: impl Fn(RestoreOptions, String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| RestoreView::new(source, database, Box::new(run), window, cx));
    let dialog = open_dialog("Restore".into(), &view, window, cx);
    view.update(cx, |view, _| view.dialog = Some(dialog));
}

/// Restores what `options` say. `ended` is told once the tool has run, also when it failed:
/// it may have restored a part.
pub fn start_restore(
    source: &Backend,
    options: RestoreOptions,
    command_line: String,
    output: &Entity<OutputPanel>,
    ended: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) {
    let file = options.file.clone();
    let (messages, run) = start(source, ToolJob::Restore(options));
    let run = cx.spawn(async move |cx| {
        let run = run.await;
        if run.is_ok() {
            cx.update(ended);
        }
        run
    });
    let tool = tool(Transfer::Restore, &file, command_line, messages, run);
    run_tool(tool, output, cx);
}

type Messages = mpsc::UnboundedReceiver<String>;

fn start(
    source: &Backend,
    job: ToolJob,
) -> (
    Messages,
    impl Future<Output = Result<ToolRun, String>> + use<>,
) {
    let (sender, messages) = mpsc::unbounded_channel();
    let request = ToolRequest {
        job,
        messages: sender,
    };
    (messages, source.run_tool(request))
}

fn tool<R>(
    transfer: Transfer,
    file: &Path,
    command_line: String,
    messages: Messages,
    run: R,
) -> Tool<R> {
    Tool {
        transfer,
        file: transfer::file_name(file),
        command_line,
        messages,
        run,
    }
}

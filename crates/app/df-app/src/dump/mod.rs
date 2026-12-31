//! "Dump" on a schema or a database: its dialog, and the tool it starts.

mod dialog;
mod names;
#[cfg(test)]
mod tests;

use df_core::dump::DumpOptions;
use gpui_kit::*;
use tokio::sync::mpsc;

use crate::backend::{Backend, DumpRequest};
use crate::dialog::open_dialog;
use crate::output::OutputPanel;
use crate::transfer::{self, Tool, Transfer, run_tool};
use dialog::DumpView;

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
        let run = move |source: &Backend, options, command_line, cx: &mut App| {
            start(source, options, command_line, &output, cx);
        };
        DumpView::new(of, Box::new(run), window, cx)
    });
    open_dialog("Dump".into(), &view, window, cx);
}

fn start(
    source: &Backend,
    options: DumpOptions,
    command_line: String,
    output: &Entity<OutputPanel>,
    cx: &mut App,
) {
    let (sender, messages) = mpsc::unbounded_channel();
    let tool = Tool {
        transfer: Transfer::Dump,
        file: transfer::file_name(&options.file),
        command_line,
        messages,
        run: source.dump(DumpRequest {
            options,
            messages: sender,
        }),
    };
    run_tool(tool, output, cx);
}

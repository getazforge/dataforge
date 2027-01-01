//! Writing the diagram to a file.

use std::path::Path;

use df_core::export::NewFile;
use gpui_kit::*;

use super::{DiagramPanel, svg};
use crate::notifications::notify;
use crate::transfer::{self, Transfer};

impl DiagramPanel {
    /// Asks for a file and writes there the diagram as it is by then.
    pub(super) fn export(&mut self, cx: &mut Context<Self>) {
        let proposed = transfer::proposed_file(&self.schema, "svg");
        let chosen = transfer::new_file(Transfer::Export, &proposed, cx);
        cx.spawn(async move |this, cx| {
            let Some(path) = chosen.await else {
                return;
            };
            // The tab may have been closed.
            let Ok(Some(text)) = this.update(cx, |this, cx| this.svg(cx)) else {
                return;
            };
            let name = transfer::file_name(&path);
            let written = cx.background_spawn(async move { write(&path, &text) });
            let notice = match written.await {
                Ok(()) => Transfer::Export.done(&name),
                Err(error) => Transfer::Export.failed(error.to_string()),
            };
            cx.update(|cx| notify(notice, cx));
        })
        .detach();
    }

    fn svg(&self, cx: &App) -> Option<String> {
        let diagram = self.diagram()?;
        let (layout, lines) = self.drawn(diagram);
        Some(svg::drawing(diagram, layout, lines, cx))
    }
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let file = NewFile::create(path)?;
    std::fs::write(file.path(), text)?;
    file.keep_blocking()
}

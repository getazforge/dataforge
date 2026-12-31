//! The consoles closed in this session, last first to come back.

use df_core::workspace::OpenTab;
use gpui_kit::*;

use super::EditorArea;

/// How many closed consoles are remembered.
const KEPT: usize = 20;

pub(super) struct ClosedConsole {
    title: SharedString,
    saved: OpenTab,
}

impl EditorArea {
    pub(super) fn remember_console(&mut self, number: u64, cx: &App) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let closed = ClosedConsole {
            title: console.panel.read(cx).name(),
            saved: console.saved(cx),
        };
        if self.closed.len() == KEPT {
            self.closed.remove(0);
        }
        self.closed.push(closed);
    }

    pub(super) fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// A console comes back with its name, text, caret and data source, on a session
    /// of its own, and one that edited a query file edits it again.
    pub(super) fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ClosedConsole { title, saved }) = self.closed.pop() else {
            return;
        };
        // Its file may have been opened again meanwhile.
        let open = saved.file.as_ref().and_then(|file| self.console_of(file));
        if let Some(number) = open {
            return self.show_console(number, window, cx);
        }
        let number = self.open_tab(Some(title), saved, window, cx);
        self.focus(number, window, cx);
    }
}

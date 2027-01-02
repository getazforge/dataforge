//! The consoles as the data sources change: each stays on its own, and says so.

use gpui_kit::component::WindowExt;
use gpui_kit::*;

use super::closing::After;
use super::{EditorArea, TextEdited};
use crate::backend::{Backend, SourceEvent, SourceKey, Sources};
use crate::dialog::open_dialog;
use crate::layouts::prompt::{PromptView, Submitted};
use crate::notifications::{Level, Notice, notify};

impl EditorArea {
    /// The data source the window is on: the active console's, or else
    /// [`Self::source_of_new`].
    pub fn source(&self, cx: &App) -> Backend {
        match self.active_console() {
            Some(console) => console.read(cx).backend().clone(),
            None => self.source_of_new(cx),
        }
    }

    /// The data source of a new console or file: the active diagram's, or the one selected
    /// in the explorer.
    pub(super) fn source_of_new(&self, cx: &App) -> Backend {
        match self.active_diagram.and_then(|id| self.diagram(id)) {
            Some(diagram) => diagram.read(cx).backend().clone(),
            None => self.explorer.read(cx).current(cx),
        }
    }

    pub(super) fn follow_sources(
        &mut self,
        sources: Entity<Sources>,
        event: &SourceEvent,
        cx: &mut Context<Self>,
    ) {
        match *event {
            SourceEvent::Listed => self.find_missing_sources(&sources, cx),
            SourceEvent::Ended { key, reopen } => self.sessions_ended(key, reopen, cx),
        }
        // The tabs name them.
        cx.emit(TextEdited);
        cx.notify();
    }

    /// A console whose source was not there takes the one that has its name now, or the
    /// first ever saved.
    fn find_missing_sources(&mut self, sources: &Entity<Sources>, cx: &mut Context<Self>) {
        let mut found = Vec::new();
        for (number, console) in &self.consoles {
            let backend = console.panel.read(cx).backend();
            if backend.source().is_err() {
                let named = sources.read(cx).named(&backend.source_name());
                found.push((*number, named));
            }
        }
        for (number, source) in found {
            if source.source().is_ok() {
                self.take_source(number, source, cx);
            }
        }
    }

    /// Tells what was lost when the user did not ask for the sessions to end.
    fn sessions_ended(&mut self, key: SourceKey, reopen: bool, cx: &mut Context<Self>) {
        let mut rolled_back = Vec::new();
        for console in self.consoles.values() {
            console.panel.update(cx, |panel, cx| {
                if panel.backend().key() == key && panel.session_ended(cx) {
                    rolled_back.push(panel.name().to_string());
                }
            });
        }
        if reopen && !rolled_back.is_empty() {
            let notice = Notice::new(Level::Error, "Transaction rolled back");
            notify(notice.detail(rolled_back.join(", ")), cx);
        }
    }

    pub(super) fn choose_source(
        &mut self,
        number: u64,
        source: &Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let console = self.consoles.get(&number);
        if console.is_some_and(|console| console.panel.read(cx).backend() != source) {
            self.end_session(number, After::Take(source.clone()), window, cx);
        }
    }

    pub(super) fn take_source(&mut self, number: u64, source: Backend, cx: &mut Context<Self>) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        self.explorer
            .update(cx, |explorer, cx| explorer.touch(source.key(), cx));
        console
            .panel
            .update(cx, |panel, cx| panel.set_backend(source, cx));
        cx.emit(TextEdited);
        cx.notify();
    }

    /// What is open on the source and would be lost with its sessions, a sentence each.
    pub fn lost_with(&self, key: SourceKey, cx: &App) -> Vec<String> {
        let mut lost = Vec::new();
        for console in self.consoles.values() {
            let panel = console.panel.read(cx);
            if panel.backend().key() == key && panel.may_lose_transaction() {
                let what = match panel.tx_state().is_open() {
                    true => "has an open transaction",
                    false => "is running a statement; its transaction will be rolled back",
                };
                lost.push(format!("{} {what}", panel.name()));
            }
        }
        lost.extend(self.pending_on(key, cx));
        lost
    }

    /// Says that the table open on the source has changes to submit, if so.
    pub(super) fn pending_on(&self, key: SourceKey, cx: &App) -> Option<String> {
        let table = self.output.read(cx).unsent_table(cx)?;
        (table.source.key() == key).then(|| format!("{table} has pending changes"))
    }

    /// Ends every session of the source, asking first when something open on it would be
    /// lost.
    pub fn disconnect(&mut self, key: SourceKey, window: &mut Window, cx: &mut Context<Self>) {
        let lost = self.lost_with(key, cx);
        let sources = self.sources.clone();
        if lost.is_empty() {
            return sources.update(cx, |sources, cx| sources.disconnect(key, cx));
        }
        let disconnect =
            move |cx: &mut App| sources.update(cx, |sources, cx| sources.disconnect(key, cx));
        self.ask_to_end(
            "Disconnect",
            lost.join("\n"),
            "Disconnect",
            disconnect,
            window,
            cx,
        );
    }

    /// Says what would be lost, and does `end` if the user agrees.
    pub(super) fn ask_to_end(
        &mut self,
        title: &'static str,
        lost: String,
        action: &'static str,
        end: impl Fn(&mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|_| PromptView::confirm(lost, action));
        let dialog = open_dialog(title.into(), &view, window, cx);
        self.disconnecting =
            Some(
                cx.subscribe_in(&view, window, move |_, _, _: &Submitted, window, cx| {
                    window.close_dialog_by_id(dialog, cx);
                    end(cx);
                }),
            );
    }
}

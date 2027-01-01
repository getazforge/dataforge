//! The changes of a saved data source made from the explorer. With the data sources window
//! open they are made in it, for its list to follow; otherwise nothing opens.

use std::rc::Rc;

use gpui_kit::*;

use super::Windows;
use crate::backend::{Backend, SourceKey};
use crate::data_sources::{SourceChange, Then, not_saved};

pub(super) type Act = Box<dyn FnOnce(&mut Windows, &mut Context<Windows>)>;

impl Windows {
    /// Writes `change`, asking first about what removing the source would lose.
    pub fn change_source(
        &mut self,
        key: SourceKey,
        change: &SourceChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ended = (*change == SourceChange::Remove).then_some(key);
        let change = change.clone();
        let write = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.once_settled(key, change.clone(), cx);
        };
        self.ask_before_ending(ended.as_slice(), write, window, cx);
    }

    /// Writes `change` after the one being written, and once the data sources window has
    /// nothing unsaved, which it asks about.
    fn once_settled(&mut self, key: SourceKey, change: SourceChange, cx: &mut Context<Self>) {
        let write = move |this: &mut Self, cx: &mut Context<Self>| {
            let windows = cx.weak_entity();
            let again: Then = {
                let change = change.clone();
                Rc::new(move |_, cx| {
                    // The main window may be gone.
                    let _ = windows.update(cx, |this, cx| {
                        this.once_settled(key, change.clone(), cx);
                    });
                })
            };
            if this.sources_let_close(&again, cx) {
                this.write_change(key, change, cx);
            }
        };
        self.once_idle(write, cx);
    }

    fn write_change(&mut self, key: SourceKey, change: SourceChange, cx: &mut Context<Self>) {
        let sources = self.sources.read(cx);
        let source = sources.iter().find(|source| source.key() == key);
        // It may have been removed meanwhile.
        let Some(name) = source.map(Backend::source_name) else {
            return;
        };
        let window = self.data_sources.as_ref();
        if window.is_some_and(|kept| !kept.window.lost) {
            return self.once_written(
                move |panel, window, cx| {
                    if let Err(error) = panel.change_saved(&name, &change, window, cx) {
                        not_saved(error, cx);
                    }
                },
                cx,
            );
        }
        let written = change.write(name, self.sources.clone(), cx);
        self.changing = Some(Vec::new());
        cx.spawn(async move |this, cx| {
            let written = written.await;
            // The main window may be gone.
            let _ = this.update(cx, |this, cx| {
                for act in this.changing.take().into_iter().flatten() {
                    this.once_idle(act, cx);
                }
                if let Err(error) = written {
                    not_saved(error, cx);
                }
            });
        })
        .detach();
    }

    /// Does `act` after the change being written without the data sources window, if any:
    /// the window would open on what was saved before it.
    pub(super) fn once_idle(
        &mut self,
        act: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        match &mut self.changing {
            Some(waiting) => waiting.push(Box::new(act)),
            None => act(self, cx),
        }
    }

    /// Whether no change is being written. Otherwise `then` runs in the main window once it
    /// is.
    pub(super) fn change_lets_close(&mut self, then: &Then, cx: &mut Context<Self>) -> bool {
        if self.changing.is_none() {
            return true;
        }
        let then = then.clone();
        let close = move |this: &mut Self, cx: &mut Context<Self>| {
            let main = this.main;
            cx.defer(move |cx| {
                // Fails only once it has gone.
                let _ = main.update(cx, |_, window, cx| then(window, cx));
            });
        };
        self.once_idle(close, cx);
        false
    }
}

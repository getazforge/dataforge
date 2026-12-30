//! Closing the window, or its project. What would be lost is asked about first, one
//! question at a time: unsaved data sources, open transactions, pending changes, tables
//! being designed.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::EditorArea;
use super::closing::After;
use super::data_sources::Then;
use crate::dialog::{DialogBody, open_dialog};

/// What to do with the work that would be lost.
struct PendingView {
    question: SharedString,
    discard: Then,
}

/// Says in `question` what would be lost, and goes on with `discard` if that is the answer.
pub(super) fn ask_about_pending(
    question: impl Into<SharedString>,
    discard: Then,
    window: &mut Window,
    cx: &mut App,
) {
    let question = question.into();
    let view = cx.new(|_| PendingView { question, discard });
    open_dialog("Pending changes".into(), &view, window, cx);
}

impl EditorArea {
    /// Whether the window may close now. When something would be lost it may not: that is
    /// asked about first, and `close` runs when the answers let the window go.
    pub fn may_close_window(
        &mut self,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let close: Then = Rc::new(close);
        let editors = cx.entity();
        let rest = {
            let close = close.clone();
            move |window: &mut Window, cx: &mut App| {
                editors.update(cx, |editors, cx| {
                    editors.close_window(close.clone(), window, cx);
                });
            }
        };
        self.sources_let_close(Rc::new(rest), window, cx) && self.work_lets_close(close, window, cx)
    }

    /// Closes the window, or asks about the next thing that would be lost.
    pub(super) fn close_window(
        &mut self,
        close: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.work_lets_close(close.clone(), window, cx) {
            // It reads the editor area, which is being updated.
            window.defer(cx, move |window, cx| close(window, cx));
        }
    }

    fn work_lets_close(
        &mut self,
        close: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_transaction = self.consoles.iter().find_map(|(number, console)| {
            let open = console.panel.read(cx).tx_state().is_open();
            open.then_some(*number)
        });
        let pending = self.output.read(cx).unsent_table(cx).cloned();
        let designed = self.unfinished_design(cx);
        if in_transaction.is_none() && pending.is_none() && designed.is_none() {
            return true;
        }
        // The question on screen, perhaps this same one, is answered first.
        if window.has_active_dialog(cx) {
            return false;
        }
        if let Some(number) = in_transaction {
            self.reveal(number, window, cx);
            self.end_session(number, After::CloseWindow(close), window, cx);
        } else if let Some(table) = pending {
            let question = format!("{table} has pending changes");
            ask_about_pending(question, close, window, cx);
        } else if let Some(id) = designed {
            self.show_designer(id, window, cx);
            let editors = cx.entity();
            let then = move |window: &mut Window, cx: &mut App| {
                editors.update(cx, |editors, cx| {
                    editors.remove_designer(id, window, cx);
                    editors.close_window(close.clone(), window, cx);
                });
            };
            ask_about_pending(self.design_question(id, cx), Rc::new(then), window, cx);
        }
        false
    }
}

impl DialogBody for PendingView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }
}

impl Render for PendingView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let then = self.discard.clone();
        let cancel = Button::new("pending-cancel")
            .label("Cancel")
            .on_click(|_, window, cx| window.close_dialog(cx));
        let discard = Button::new("pending-discard")
            .label("Discard")
            .danger()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                then(window, cx);
            });
        let question = div()
            .id("pending-question")
            .test_support()
            .role(Role::Label)
            .aria_label(self.question.clone())
            .child(self.question.clone());
        v_flex()
            .gap_3()
            .child(question)
            .child(h_flex().gap_2().justify_end().child(cancel).child(discard))
    }
}

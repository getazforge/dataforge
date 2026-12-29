//! Closing a console. One with an open transaction first asks what to do with it,
//! and stays open unless the transaction ends as answered.

use std::rc::Rc;

use df_core::{CloseAnswer, TxState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::EditorArea;
use crate::backend::TxRequest;
use crate::console::ConsolePanel;

/// What follows the end of a transaction.
type AfterEnd = Rc<dyn Fn(&mut EditorArea, &mut Window, &mut Context<EditorArea>)>;

enum CloseEvent {
    /// Commit or roll back, then close.
    Answer(CloseAnswer),
    /// Cancel what the console is running, which the answer waits for.
    Stop,
}

/// The content of the dialog: the question, and why the answer failed.
struct CloseView {
    console: Entity<ConsolePanel>,
    connection: SharedString,
    /// The answer sent and not yet done.
    sent: Option<CloseAnswer>,
    error: Option<SharedString>,
    _observe_console: Subscription,
}

impl CloseView {
    fn new(console: Entity<ConsolePanel>, connection: String, cx: &mut Context<Self>) -> Self {
        let observe_console = cx.observe(&console, |_, _, cx| cx.notify());
        Self {
            console,
            connection: connection.into(),
            sent: None,
            error: None,
            _observe_console: observe_console,
        }
    }

    fn answer(&mut self, answer: CloseAnswer, cx: &mut Context<Self>) {
        self.sent = Some(answer);
        self.error = None;
        cx.emit(CloseEvent::Answer(answer));
        cx.notify();
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.sent = None;
        self.error = Some(error.into());
        cx.notify();
    }

    fn buttons(&self, state: TxState, cx: &mut Context<Self>) -> impl IntoElement {
        let answer = |id: &'static str, label: &'static str, answer: CloseAnswer, enabled: bool| {
            Button::new(id)
                .label(label)
                .loading(self.sent == Some(answer))
                .disabled(!enabled || self.sent.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.answer(answer, cx)))
        };
        let commit = answer(
            "close-commit",
            "Commit",
            CloseAnswer::Commit,
            state == TxState::InTransaction,
        );
        let rollback = answer(
            "close-rollback",
            "Roll back",
            CloseAnswer::Rollback,
            state.is_open(),
        );
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("close-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        // While the answer runs, the dialog stays for its result.
                        if this.sent.is_some() {
                            cx.emit(CloseEvent::Stop);
                        } else {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .child(rollback.danger())
            .child(commit.primary())
    }
}

impl EventEmitter<CloseEvent> for CloseView {}

impl Render for CloseView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.console.read(cx).tx_state();
        let question = match state {
            TxState::Idle => None,
            TxState::InTransaction => Some(format!("Open transaction on {}", self.connection)),
            TxState::Failed => Some(format!("Failed transaction on {}", self.connection)),
        };
        let danger = cx.theme().danger;
        let line = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .test_support()
                .role(Role::Label)
                .aria_label(text.clone())
                .child(text)
        };
        v_flex()
            .gap_3()
            .children(question.map(|text| line("close-question", text.into())))
            .children(
                self.error
                    .clone()
                    .map(|error| line("close-error", error).text_color(danger)),
            )
            .child(self.buttons(state, cx))
    }
}

impl EditorArea {
    /// Closes a console once its query file is saved, asking first when that fails or
    /// its transaction is open.
    pub(super) fn close(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.save_file(number, cx) {
            Ok(()) => self.close_saved(number, window, cx),
            Err(error) => self.ask_about_file(number, &error, true, window, cx),
        }
    }

    pub(super) fn close_saved(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        if !console.panel.read(cx).tx_state().is_open() {
            self.remove(number, window, cx);
            return;
        }
        let remove = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.remove(number, window, cx);
        };
        self.ask_about_transaction(number, remove, window, cx);
    }

    /// Asks what becomes of a console's open transaction; `then` follows once it ended as
    /// answered.
    pub(super) fn ask_about_transaction(
        &mut self,
        number: u64,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let panel = console.panel.clone();
        let then: AfterEnd = Rc::new(then);
        let title = SharedString::from(format!("Close {}", panel.read(cx).name()));
        let connection = self.backend.source_name();
        let view = cx.new(|cx| CloseView::new(panel, connection, cx));
        let dialog = open_dialog(title, &view, window, cx);
        self.closing = Some(cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &CloseEvent, window, cx| match *event {
                CloseEvent::Stop => this.backend.stop(number),
                CloseEvent::Answer(answer) => {
                    let asked = (view.clone(), dialog);
                    this.end_transaction(number, answer, asked, then.clone(), window, cx);
                }
            },
        ));
    }

    /// Ends the transaction as answered, then goes on with `then`; a failure
    /// stays in the dialog.
    fn end_transaction(
        &mut self,
        number: u64,
        answer: CloseAnswer,
        (view, dialog): (Entity<CloseView>, DialogId),
        then: AfterEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let request = TxRequest::Close(answer);
        let ended = console
            .panel
            .update(cx, |panel, cx| panel.request_transaction(request, cx));
        cx.spawn_in(window, async move |this, cx| {
            let ended = ended.await;
            this.update_in(cx, |this, window, cx| match ended {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    then(this, window, cx);
                }
                Err(error) => view.update(cx, |view, cx| view.failed(error, cx)),
            })
        })
        .detach();
    }
}

/// A modal that only its Cancel button and Escape close, and neither while an answer
/// runs.
fn open_dialog(
    title: SharedString,
    view: &Entity<CloseView>,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let view = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let running = view.clone();
        dialog
            .title(title.clone())
            .close_button(false)
            .overlay_closable(false)
            // Enter ends nothing: the answer takes a click.
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| running.read(cx).sent.is_none())
            .child(view.clone())
    })
}

//! Closing a console or its session, or giving it another data source. One that
//! [may lose a transaction](ConsolePanel::may_lose_transaction) first asks what to do
//! with it, and stays as it is unless the transaction ends as answered.

use df_core::{CloseAnswer, TxState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::EditorArea;
use crate::backend::{Backend, TxRequest};
use crate::console::ConsolePanel;
use crate::data_sources::Then;

/// What follows once a console has no transaction open.
#[derive(Clone)]
pub(super) enum After {
    Close,
    /// The window closes, unless something else would be lost.
    CloseWindow(Then),
    /// It goes on with this source.
    Take(Backend),
    /// It stays, without a session until its next run.
    Disconnect,
}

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
        // The run asked about may have ended with nothing open: the answer then only goes
        // on. After a failed answer with nothing open there is nothing to answer.
        let rollback = answer(
            "close-rollback",
            "Roll back",
            CloseAnswer::Rollback,
            state.is_open() || self.error.is_none(),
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
        let console = self.console.read(cx);
        let state = console.tx_state();
        let on = &self.connection;
        let question = match state {
            TxState::InTransaction => Some(format!("Open transaction on {on}")),
            TxState::Failed => Some(format!("Failed transaction on {on}")),
            TxState::Idle if console.may_lose_transaction() => Some(format!(
                "Statement running on {on}; its transaction will be rolled back"
            )),
            TxState::Idle => self
                .error
                .is_none()
                .then(|| format!("No open transaction on {on}")),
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
    /// a transaction may be lost.
    pub(super) fn close(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.save_file(number, cx) {
            Ok(()) => self.close_saved(number, window, cx),
            Err(error) => self.ask_about_file(number, &error, true, window, cx),
        }
    }

    pub(super) fn close_saved(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.end_session(number, After::Close, window, cx);
    }

    /// Goes on with `then`, asking first about a transaction that may be lost.
    pub(super) fn end_session(
        &mut self,
        number: u64,
        then: After,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let panel = console.panel.clone();
        if !panel.read(cx).may_lose_transaction() {
            return self.session_may_end(number, then, window, cx);
        }
        let title = match &then {
            After::Close | After::CloseWindow(_) => {
                format!("Close {}", panel.read(cx).name()).into()
            }
            After::Take(_) => SharedString::from("Change data source"),
            After::Disconnect => format!("Close session of {}", panel.read(cx).name()).into(),
        };
        let connection = panel.read(cx).backend().source_name();
        let running = panel.clone();
        let view = cx.new(|cx| CloseView::new(panel, connection, cx));
        let dialog = open_dialog(title, &view, window, cx);
        self.closing = Some(cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &CloseEvent, window, cx| match *event {
                CloseEvent::Stop => running.read(cx).stop(),
                CloseEvent::Answer(answer) => {
                    let then = then.clone();
                    this.end_transaction(number, answer, then, view.clone(), dialog, window, cx);
                }
            },
        ));
    }

    fn session_may_end(
        &mut self,
        number: u64,
        then: After,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match then {
            After::Close => self.remove(number, window, cx),
            After::CloseWindow(close) => self.close_window(close, window, cx),
            After::Take(source) => self.take_source(number, source, cx),
            After::Disconnect => {
                if let Some(console) = self.consoles.get(&number) {
                    console.panel.update(cx, |panel, cx| panel.disconnect(cx));
                }
            }
        }
    }

    /// Ends the transaction as answered, then goes on with `then`; a failure stays in the
    /// dialog. The run the question was about may have ended with nothing open.
    #[expect(clippy::too_many_arguments, reason = "the dialog and its answer")]
    fn end_transaction(
        &mut self,
        number: u64,
        answer: CloseAnswer,
        then: After,
        view: Entity<CloseView>,
        dialog: DialogId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        if !console.panel.read(cx).may_lose_transaction() {
            window.close_dialog_by_id(dialog, cx);
            return self.session_may_end(number, then, window, cx);
        }
        // Answered after what is running, and a no-op if that leaves nothing open.
        let request = TxRequest::Close(answer);
        let ended = console
            .panel
            .update(cx, |panel, cx| panel.request_transaction(request, cx));
        cx.spawn_in(window, async move |this, cx| {
            let ended = ended.await;
            this.update_in(cx, |this, window, cx| match ended {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    this.session_may_end(number, then, window, cx);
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

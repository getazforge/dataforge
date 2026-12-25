//! The console's transaction: its mode, Commit and Roll back, and the badge of an
//! open one.

use df_core::{CloseAnswer, TxMode, TxState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable, Selectable, h_flex};
use gpui_kit::*;

use super::{ConsolePanel, ShowOutput};
use crate::backend::{TxReport, TxRequest};

impl ConsolePanel {
    pub fn tx_state(&self) -> TxState {
        self.tx_state
    }

    #[cfg(test)]
    pub fn tx_mode(&self) -> TxMode {
        self.mode
    }

    /// Sends the request to the console's session, and logs what came of it: a change
    /// of mode only when it is refused.
    pub fn request_transaction(
        &mut self,
        request: TxRequest,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let answer = self.backend.transaction(self.number, request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.transaction_answered(request, answer, cx)
            })
            .map_err(|_| "the console has closed".to_owned())?
        })
    }

    fn transaction_answered(
        &mut self,
        request: TxRequest,
        answer: Result<TxReport, String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let error = match answer {
            Ok(report) => {
                self.tx_state = report.state;
                report.error
            }
            Err(error) => Some(error),
        };
        if let (TxRequest::SetMode(mode), None) = (request, &error) {
            self.mode = mode;
        } else {
            let action = action_name(request);
            self.output.update(cx, |output, cx| {
                output.record_action(action, error.clone(), cx)
            });
            // Commit and Roll back put the output on screen when pressed, and the
            // dialog that closes a console shows its own errors.
            if matches!(request, TxRequest::SetMode(_)) {
                cx.emit(ShowOutput);
            }
        }
        cx.notify();
        error.map_or(Ok(()), Err)
    }

    /// `answer`, once the console has taken the transaction state it reports.
    pub(super) fn learning_tx_state<T: 'static>(
        &self,
        answer: impl Future<Output = Result<T, String>> + 'static,
        tx_state: fn(&T) -> TxState,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<T, String>> + 'static {
        let this = cx.weak_entity();
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            if let Ok(report) = &answer {
                // A closed console has no badge left to update.
                let _ = this.update(&mut cx, |this, cx| {
                    this.tx_state = tx_state(report);
                    cx.notify();
                });
            }
            answer
        }
    }

    pub(super) fn transaction_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = |id: &'static str, label: &'static str, tooltip: &'static str, mode| {
            Button::new(id)
                .label(label)
                .tooltip(tooltip)
                .ghost()
                .selected(self.mode == mode)
        };
        let send = |request| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                // As Run does: the console acted on is the one the status bar follows.
                this.editor.focus_handle(cx).focus(window, cx);
                // Focus alone does not activate a console whose editor already had
                // it, and the line these log has to be on screen.
                if matches!(request, TxRequest::Commit | TxRequest::Rollback) {
                    cx.emit(ShowOutput);
                }
                this.request_transaction(request, cx).detach();
            })
        };
        h_flex()
            .flex_1()
            .gap_2()
            .child(
                h_flex()
                    .child(
                        mode("tx-auto", "Auto", "Auto commit", TxMode::Auto)
                            .on_click(send(TxRequest::SetMode(TxMode::Auto))),
                    )
                    .child(
                        mode("tx-manual", "Manual", "Manual commit", TxMode::Manual)
                            .on_click(send(TxRequest::SetMode(TxMode::Manual))),
                    ),
            )
            .child(
                Button::new("commit")
                    .label("Commit")
                    .disabled(self.tx_state != TxState::InTransaction)
                    .on_click(send(TxRequest::Commit)),
            )
            .child(
                Button::new("rollback")
                    .label("Roll back")
                    .disabled(!self.tx_state.is_open())
                    .on_click(send(TxRequest::Rollback)),
            )
            .child(div().flex_1())
            .children(tx_badge(self.tx_state))
    }
}

/// What an open transaction is called on the console and in the status bar.
pub fn tx_badge(state: TxState) -> Option<impl IntoElement> {
    let (text, tag) = match state {
        TxState::Idle => return None,
        TxState::InTransaction => ("In transaction", Tag::warning()),
        TxState::Failed => ("Transaction failed", Tag::danger()),
    };
    let badge = div()
        .id("tx-badge")
        .test_support()
        .role(Role::Label)
        .aria_label(text)
        .child(tag.child(text));
    Some(badge)
}

fn action_name(request: TxRequest) -> &'static str {
    match request {
        TxRequest::SetMode(TxMode::Auto) => "auto commit",
        TxRequest::SetMode(TxMode::Manual) => "manual commit",
        TxRequest::Commit | TxRequest::Close(CloseAnswer::Commit) => "commit",
        TxRequest::Rollback | TxRequest::Close(CloseAnswer::Rollback) => "rollback",
        TxRequest::Close(CloseAnswer::Cancel) => "cancel",
    }
}

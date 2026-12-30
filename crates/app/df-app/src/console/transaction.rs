//! The console's transaction: its mode, Commit and Roll back, and the badge of an
//! open one.

use std::time::SystemTime;

use df_core::{CloseAnswer, TxMode, TxState};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex};
use gpui_kit::*;

use super::{ConsolePanel, ShowOutput};
use crate::backend::{TxReport, TxRequest};
use crate::icons::icon_button;
use crate::output::log::clock;
use crate::source_label::dot;

impl ConsolePanel {
    pub fn tx_state(&self) -> TxState {
        self.tx_state
    }

    pub(super) fn set_tx_state(&mut self, state: TxState) {
        self.tx_state = state;
        self.tx_since = state
            .is_open()
            .then(|| self.tx_since.unwrap_or_else(SystemTime::now));
    }

    /// What an open transaction is called, with the time it started at.
    fn tx_text(&self) -> Option<SharedString> {
        let what = match self.tx_state {
            TxState::Idle => return None,
            TxState::InTransaction => "In transaction",
            TxState::Failed => "Transaction failed",
        };
        let since = self.tx_since.map(clock).unwrap_or_default();
        Some(format!("{what} · {since}").into())
    }

    /// The open transaction, for the console and the status bar.
    pub fn tx_badge(&self) -> Option<impl IntoElement + use<>> {
        let text = self.tx_text()?;
        let tag = match self.tx_state {
            TxState::Failed => Tag::danger(),
            _ => Tag::warning(),
        };
        let badge = div()
            .id("tx-badge")
            .test_support()
            .role(Role::Label)
            .aria_label(text.clone())
            .child(tag.small().child(text));
        Some(badge)
    }

    /// The open transaction, for the tab, which is there while another is shown.
    pub(super) fn tx_mark(&self, cx: &App) -> Option<AnyElement> {
        let text = self.tx_text()?;
        let theme = cx.theme();
        let color = match self.tx_state {
            TxState::Failed => theme.danger,
            _ => theme.warning,
        };
        let mark = div()
            .id(("tab-transaction", self.number))
            .test_support()
            .role(Role::Label)
            .aria_label(text.clone())
            .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
            .child(dot(color));
        Some(mark.into_any_element())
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
        let session = self.session;
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                if this.session != session {
                    return Err("Disconnected".to_owned());
                }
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
                self.set_tx_state(report.state);
                self.tell_changes(cx);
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
        let (this, session) = (cx.weak_entity(), self.session);
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            if let Ok(report) = &answer {
                // A closed console has no badge left to update.
                let _ = this.update(&mut cx, |this, cx| {
                    if this.session == session {
                        this.set_tx_state(tx_state(report));
                        cx.notify();
                    }
                });
            }
            answer
        }
    }

    pub(super) fn transaction_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_menu = self.mode_menu(cx);
        let send = |request| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                // As Run does: the console acted on is the one the status bar follows.
                this.editor.focus_handle(cx).focus(window, cx);
                // Focus alone does not activate a console whose editor already had
                // it, and the line this logs has to be on screen.
                cx.emit(ShowOutput);
                this.request_transaction(request, cx).detach();
            })
        };
        h_flex()
            .flex_1()
            .gap_1()
            .child(mode_menu)
            .child(
                icon_button("commit", IconName::Check, "Commit")
                    .disabled(self.tx_state != TxState::InTransaction)
                    .on_click(send(TxRequest::Commit)),
            )
            .child(
                icon_button("rollback", IconName::Undo2, "Roll back")
                    .disabled(!self.tx_state.is_open())
                    .on_click(send(TxRequest::Rollback)),
            )
            .child(div().flex_1())
            .children(self.tx_badge())
    }

    /// The transaction mode, to be changed for the other.
    fn mode_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.mode;
        let this = cx.weak_entity();
        let button = Button::new("tx-mode")
            .label(mode_name(current))
            .tooltip("Transaction mode")
            .ghost()
            .small()
            .dropdown_caret(true);
        button.dropdown_menu(move |menu, _, _| {
            let modes = [("tx-auto", TxMode::Auto), ("tx-manual", TxMode::Manual)];
            modes.into_iter().fold(menu, |menu, (id, mode)| {
                let this = this.clone();
                let name = mode_name(mode);
                let item =
                    PopupMenuItem::element(move |_, _| div().id(id).test_support().child(name))
                        .accessibility_label(name)
                        .checked(mode == current);
                menu.item(item.on_click(move |_, window, cx| {
                    // A console closed meanwhile has no mode to change.
                    let _ = this.update(cx, |this, cx| this.change_mode(mode, window, cx));
                }))
            })
        })
    }

    fn change_mode(&mut self, mode: TxMode, window: &mut Window, cx: &mut Context<Self>) {
        // As Run does: the console acted on is the one the status bar follows. The menu
        // gives the focus back first.
        let editor = self.editor.focus_handle(cx);
        window.defer(cx, move |window, cx| editor.focus(window, cx));
        self.request_transaction(TxRequest::SetMode(mode), cx)
            .detach();
    }
}

fn mode_name(mode: TxMode) -> &'static str {
    match mode {
        TxMode::Auto => "Auto",
        TxMode::Manual => "Manual",
    }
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

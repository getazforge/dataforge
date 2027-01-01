//! The console's transaction: its mode and isolation level, Commit and Roll back, and
//! the badge of an open one.

use std::time::SystemTime;

use df_core::{CloseAnswer, Isolation, TxMode, TxState, isolation_levels};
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

pub(super) const DISCONNECTED: &str = "Disconnected";

/// `text` in the colour of a session in `state`.
pub(crate) fn tx_tag(state: TxState, text: SharedString) -> Tag {
    let tag = match state {
        TxState::Idle => Tag::secondary(),
        TxState::InTransaction => Tag::warning(),
        TxState::Failed => Tag::danger(),
    };
    tag.small().child(text)
}

impl ConsolePanel {
    pub fn tx_state(&self) -> TxState {
        self.tx_state
    }

    /// Whether ending the session may roll something back. A statement running in manual
    /// mode counts: its transaction is only known once it ends.
    pub fn may_lose_transaction(&self) -> bool {
        self.tx_state.is_open() || (self.mode == TxMode::Manual && self.is_running())
    }

    pub(super) fn set_tx_state(&mut self, state: TxState) {
        self.tx_state = state;
        self.tx_since = state
            .is_open()
            .then(|| self.tx_since.unwrap_or_else(SystemTime::now));
    }

    /// What an open transaction is called, with the time it started at.
    pub fn tx_text(&self) -> Option<SharedString> {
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
        let badge = div()
            .id("tx-badge")
            .test_support()
            .role(Role::Label)
            .aria_label(text.clone())
            .child(tx_tag(self.tx_state, text));
        Some(badge)
    }

    /// The open transaction, or that its session was closed, for the tab, which is there
    /// while another is shown.
    pub(super) fn tx_mark(&self, cx: &App) -> Option<AnyElement> {
        let closed = self.disconnected.then(|| DISCONNECTED.into());
        let text = self.tx_text().or(closed)?;
        let theme = cx.theme();
        let color = match self.tx_state {
            TxState::Idle => theme.muted_foreground,
            TxState::InTransaction => theme.warning,
            TxState::Failed => theme.danger,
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
    /// of mode or isolation level only when it is refused.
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
        match (request, &error) {
            (TxRequest::SetMode(mode), None) => self.mode = mode,
            (TxRequest::SetIsolation(level), None) => self.isolation = level,
            _ => {
                let action = action_name(request);
                self.output.update(cx, |output, cx| {
                    output.record_action(action, error.clone(), cx)
                });
                // Commit and Roll back put the output on screen when pressed, and the
                // dialog that closes a console shows its own errors.
                if matches!(request, TxRequest::SetMode(_) | TxRequest::SetIsolation(_)) {
                    cx.emit(ShowOutput);
                }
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

    /// The transaction mode and, where the engine has a choice, the isolation level.
    fn mode_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (current, level) = (self.mode, self.isolation);
        let levels = isolation_levels(self.engine());
        let this = cx.weak_entity();
        let label = match level {
            Isolation::DatabaseDefault => mode_name(current).to_owned(),
            _ => format!("{} · {}", mode_name(current), isolation_name(level)),
        };
        let button = Button::new("tx-mode")
            .label(label)
            .tooltip("Transaction")
            .ghost()
            .small()
            .dropdown_caret(true);
        button.dropdown_menu(move |menu, _, _| {
            let modes = [("tx-auto", TxMode::Auto), ("tx-manual", TxMode::Manual)];
            let menu = modes.into_iter().fold(menu, |menu, (id, mode)| {
                let request = TxRequest::SetMode(mode);
                let item = choice(&this, id, mode_name(mode), request);
                menu.item(item.checked(mode == current))
            });
            if levels.is_empty() {
                return menu;
            }
            let menu = menu.separator().label("Isolation");
            levels.iter().fold(menu, |menu, &offered| {
                let name = isolation_name(offered);
                let request = TxRequest::SetIsolation(offered);
                let item = choice(&this, name, name, request);
                menu.item(item.checked(offered == level))
            })
        })
    }

    fn choose(&mut self, request: TxRequest, window: &mut Window, cx: &mut Context<Self>) {
        // As Run does: the console acted on is the one the status bar follows. The menu
        // gives the focus back first.
        let editor = self.editor.focus_handle(cx);
        window.defer(cx, move |window, cx| editor.focus(window, cx));
        self.request_transaction(request, cx).detach();
    }
}

/// An entry of the transaction menu, which asks `request` of the console.
fn choice(
    console: &WeakEntity<ConsolePanel>,
    id: &'static str,
    name: &'static str,
    request: TxRequest,
) -> PopupMenuItem {
    let console = console.clone();
    PopupMenuItem::element(move |_, _| div().id(id).test_support().child(name))
        .accessibility_label(name)
        .on_click(move |_, window, cx| {
            // A console closed meanwhile has nothing to change.
            let _ = console.update(cx, |this, cx| this.choose(request, window, cx));
        })
}

fn mode_name(mode: TxMode) -> &'static str {
    match mode {
        TxMode::Auto => "Auto",
        TxMode::Manual => "Manual",
    }
}

fn isolation_name(level: Isolation) -> &'static str {
    match level {
        Isolation::DatabaseDefault => "Default",
        Isolation::ReadUncommitted => "Read uncommitted",
        Isolation::ReadCommitted => "Read committed",
        Isolation::RepeatableRead => "Repeatable read",
        Isolation::Serializable => "Serializable",
    }
}

fn action_name(request: TxRequest) -> &'static str {
    match request {
        TxRequest::SetMode(TxMode::Auto) => "auto commit",
        TxRequest::SetMode(TxMode::Manual) => "manual commit",
        TxRequest::SetIsolation(_) => "isolation level",
        TxRequest::Commit | TxRequest::Close(CloseAnswer::Commit) => "commit",
        TxRequest::Rollback | TxRequest::Close(CloseAnswer::Rollback) => "rollback",
        TxRequest::Close(CloseAnswer::Cancel) => "cancel",
    }
}

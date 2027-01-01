//! The dialog that asks for a data source's password, or for its bastion's.

use df_core::connection::SecretKind;
use forge_secrets::Secret;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::{DialogBody, open_dialog};

/// Asks for that secret of `source`; `action` names the button that gives it. `answer`
/// runs once, with `None` when the user cancels. It is dropped without running if the
/// window closes first.
pub fn ask(
    kind: SecretKind,
    source: SharedString,
    action: &'static str,
    answer: impl FnOnce(Option<Secret>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| PasswordView::new(kind, action, window, cx));
    let title = format!("{} for {source}", kind.title());
    let dialog = open_dialog(title.into(), &view, window, cx);
    let mut answer = Some(answer);
    // Ends with the view.
    window
        .subscribe(&view, cx, move |_, answered: &Answered, window, cx| {
            // A second Escape or Enter can come while the dialog fades out.
            if let Some(answer) = answer.take() {
                window.close_dialog_by_id(dialog, cx);
                answer(answered.0.clone(), window, cx);
            }
        })
        .detach();
}

/// What was typed, or `None` for a cancel.
struct Answered(Option<Secret>);

struct PasswordView {
    kind: SecretKind,
    password: Entity<InputState>,
    action: &'static str,
    _events: Subscription,
}

impl PasswordView {
    fn new(
        kind: SecretKind,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let events = cx.subscribe(&password, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        Self {
            kind,
            password,
            action,
            _events: events,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let typed = self.password.read(cx).value();
        if !typed.is_empty() {
            cx.emit(Answered(Some(Secret::new(typed.to_string()))));
        }
    }
}

impl EventEmitter<Answered> for PasswordView {}

impl DialogBody for PasswordView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.password)
    }

    fn is_running(&self) -> bool {
        false
    }

    /// Never called: who asked shows what fails, once the dialog is closed.
    fn failed(&mut self, _: String, _: &mut Context<Self>) {}

    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        cx.emit(Answered(None));
        true
    }
}

impl Render for PasswordView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.password.read(cx).value().is_empty();
        v_flex()
            .gap_3()
            .child(Input::new(&self.password).aria_label(self.kind.title()))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("password-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Answered(None)))),
                    )
                    .child(
                        Button::new("password-submit")
                            .label(self.action)
                            .primary()
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;

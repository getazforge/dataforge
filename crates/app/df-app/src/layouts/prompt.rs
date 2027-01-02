//! The dialog that asks for the name of a layout or a query file, or for another line of
//! text, or to confirm a deletion, and shows why the store refused. It changes nothing itself.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::{DialogBody, message, open_dialog};

/// The dialog was submitted, with the name typed; empty where none is asked.
pub struct Submitted(pub SharedString);

pub struct PromptView {
    /// Or a question to confirm.
    name: Option<Entity<InputState>>,
    label: &'static str,
    question: Option<SharedString>,
    action: &'static str,
    error: Option<SharedString>,
    /// Set while an answer is awaited; closing the dialog drops it.
    waiting: Option<Task<()>>,
    _name_events: Option<Subscription>,
}

impl PromptView {
    /// Asks for a name, starting from `current`.
    pub fn name(
        current: &str,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = current.to_owned();
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(current);
            // Typing replaces the old name.
            input.select_all(window, cx);
            input
        });
        let events = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        Self {
            name: Some(input),
            label: "Name",
            question: None,
            action,
            error: None,
            waiting: None,
            _name_events: Some(events),
        }
    }

    /// Asks for what `label` says instead of a name.
    pub fn labelled(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    /// Asks to confirm a deletion.
    pub fn confirm(question: String, action: &'static str) -> Self {
        Self {
            name: None,
            label: "",
            question: Some(question.into()),
            action,
            error: None,
            waiting: None,
            _name_events: None,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name.as_ref().map(|input| input.read(cx).value());
        cx.emit(Submitted(name.unwrap_or_default()));
    }
}

impl EventEmitter<Submitted> for PromptView {}

/// Opens a dialog that does `change` with what is typed, and stays to show why not. It
/// listens for as long as the subscription is kept.
pub fn ask<T: 'static, E: ToString>(
    title: &'static str,
    view: &Entity<PromptView>,
    window: &mut Window,
    cx: &mut Context<T>,
    change: impl Fn(&mut T, &str, &mut Context<T>) -> Result<(), E> + 'static,
) -> Subscription {
    let dialog = open_dialog(title.into(), view, window, cx);
    cx.subscribe_in(
        view,
        window,
        move |this, view, Submitted(typed): &Submitted, window, cx| match change(this, typed, cx) {
            Ok(()) => window.close_dialog_by_id(dialog, cx),
            Err(error) => view.update(cx, |view, cx| view.failed(error.to_string(), cx)),
        },
    )
}

/// As [`ask`], for a change whose answer comes later: the dialog waits for it. What is
/// submitted meanwhile takes its place.
pub fn ask_and_wait<T: 'static, A>(
    title: &'static str,
    view: &Entity<PromptView>,
    window: &mut Window,
    cx: &mut Context<T>,
    change: impl Fn(&mut T, &str, &mut Context<T>) -> A + 'static,
) -> Subscription
where
    A: Future<Output = Result<(), String>> + 'static,
{
    let dialog = open_dialog(title.into(), view, window, cx);
    cx.subscribe_in(
        view,
        window,
        move |this, view, Submitted(typed): &Submitted, window, cx| {
            let answer = change(this, typed, cx);
            view.update(cx, |view, cx| {
                view.waiting = Some(cx.spawn_in(window, async move |view, cx| {
                    let answer = answer.await;
                    // The window may be gone.
                    let _ = match answer {
                        Ok(()) => cx.update(|window, cx| window.close_dialog_by_id(dialog, cx)),
                        Err(error) => view.update(cx, |view, cx| view.failed(error, cx)),
                    };
                }));
                cx.notify();
            });
        },
    )
}

impl DialogBody for PromptView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        self.name.as_ref()
    }

    fn is_running(&self) -> bool {
        false
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.waiting = None;
        self.error = Some(error.into());
        cx.notify();
    }
}

impl Render for PromptView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let submit = Button::new("layout-submit")
            .label(self.action)
            .loading(self.waiting.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        let submit = if self.name.is_some() {
            submit.primary()
        } else {
            submit.danger()
        };
        v_flex()
            .gap_3()
            .children(
                self.name
                    .as_ref()
                    .map(|input| Input::new(input).aria_label(self.label)),
            )
            .children(self.question.clone())
            .children(
                self.error
                    .clone()
                    .map(|error| message("layout-error", error, danger)),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("layout-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(submit),
            )
    }
}

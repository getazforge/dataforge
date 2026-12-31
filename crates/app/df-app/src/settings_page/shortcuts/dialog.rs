//! The dialog that records the keys of a command and says what already has them.

use df_core::keymap::{Action, Shortcut};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::keys_field::{KeysEvent, KeysField};
use super::troubles::Troubles;
use crate::dialog::{DialogBody, message};
use crate::preferences;

/// The keys to give the command.
pub struct Chosen(pub Shortcut);

pub struct KeysDialog {
    action: Action,
    field: Entity<KeysField>,
    _field_events: Subscription,
}

impl KeysDialog {
    pub fn new(action: Action, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| KeysField::new("shortcut-keys", cx));
        let events = cx.subscribe(&field, |this, _, event, cx| match event {
            KeysEvent::Changed => cx.notify(),
            KeysEvent::Entered => this.submit(cx),
        });
        Self {
            action,
            field,
            _field_events: events,
        }
    }

    /// The keys pressed and what is wrong with them, if anything.
    fn chosen(&self, cx: &App) -> Option<(Shortcut, Troubles)> {
        let keys = self.field.read(cx).keys()?;
        let keymap = preferences::keymap(cx).clone();
        let troubles = Troubles::of(&keymap.with(self.action, Some(keys)));
        Some((keys, troubles))
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if let Some((keys, troubles)) = self.chosen(cx)
            && !troubles.forbid(self.action)
        {
            cx.emit(Chosen(keys));
        }
    }
}

impl EventEmitter<Chosen> for KeysDialog {}

impl Focusable for KeysDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl DialogBody for KeysDialog {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }
}

impl Render for KeysDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.chosen(cx);
        let ready = chosen
            .as_ref()
            .is_some_and(|(_, troubles)| !troubles.forbid(self.action));
        let trouble = chosen.and_then(|(_, troubles)| troubles.text(self.action));
        let trouble = trouble.map(|text| message("shortcut-trouble", text, cx.theme().warning));
        v_flex()
            .gap_3()
            .child(self.field.clone())
            .child(
                Checkbox::new("two-strokes")
                    .label("Second stroke")
                    .checked(self.field.read(cx).two_strokes())
                    .on_click(cx.listener(|this, &two: &bool, window, cx| {
                        this.field.update(cx, |field, cx| {
                            field.set_two_strokes(two, cx);
                            field.focus_handle(cx).focus(window, cx);
                        });
                    })),
            )
            .children(trouble)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("shortcut-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("shortcut-save")
                            .label("Save")
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

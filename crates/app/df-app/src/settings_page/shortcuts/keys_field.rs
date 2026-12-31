//! The box that takes the keys pressed in it instead of doing what they do.

use df_core::keymap::{Chord, Shortcut};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Sizable, ThemeStyled, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::icons::icon_button;
use crate::shortcuts::pressed;

/// As a small input.
const HEIGHT: Pixels = px(24.);

pub enum KeysEvent {
    Changed,
    /// Enter, which is never recorded alone.
    Entered,
}

pub struct KeysField {
    id: &'static str,
    keys: Option<Shortcut>,
    /// Whether the stroke after the first is added to it instead of replacing it.
    two_strokes: bool,
    focus_handle: FocusHandle,
    _presses: Subscription,
}

impl KeysField {
    pub fn new(id: &'static str, cx: &mut Context<Self>) -> Self {
        let field = cx.weak_entity();
        // Ahead of the key bindings, for the keys that already do something.
        let presses = cx.intercept_keystrokes(move |event, window, cx| {
            // The field is gone only while its window closes.
            let _ = field.update(cx, |field, cx| field.press(&event.keystroke, window, cx));
        });
        Self {
            id,
            keys: None,
            two_strokes: false,
            focus_handle: cx.focus_handle().tab_stop(true),
            _presses: presses,
        }
    }

    pub fn keys(&self) -> Option<Shortcut> {
        self.keys
    }

    pub fn two_strokes(&self) -> bool {
        self.two_strokes
    }

    pub fn set_two_strokes(&mut self, two: bool, cx: &mut Context<Self>) {
        self.two_strokes = two;
        let keys = self.keys.map(|keys| match two {
            true => keys,
            false => keys.first.into(),
        });
        self.set(keys, cx);
    }

    fn set(&mut self, keys: Option<Shortcut>, cx: &mut Context<Self>) {
        self.keys = keys;
        cx.emit(KeysEvent::Changed);
        cx.notify();
    }

    fn press(&mut self, keystroke: &Keystroke, window: &Window, cx: &mut Context<Self>) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        match keystroke.key.as_str() {
            // They leave the field, and what it is in.
            "tab" => return,
            "escape" if self.keys.is_none() => return,
            "escape" => self.set(None, cx),
            "enter" if !keystroke.modifiers.modified() && !keystroke.modifiers.shift => {
                cx.emit(KeysEvent::Entered);
            }
            _ => {
                if let Some(chord) = pressed(keystroke, cx) {
                    self.record(chord, cx);
                }
            }
        }
        cx.stop_propagation();
    }

    fn record(&mut self, chord: Chord, cx: &mut Context<Self>) {
        let first = self
            .keys
            .filter(|keys| self.two_strokes && keys.second.is_none());
        let keys = match first {
            Some(Shortcut { first, .. }) => Shortcut {
                first,
                second: Some(chord),
            },
            None => chord.into(),
        };
        self.set(Some(keys), cx);
    }
}

impl EventEmitter<KeysEvent> for KeysField {}

impl Focusable for KeysField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for KeysField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let keys = self.keys.map(|keys| SharedString::from(keys.to_string()));
        let color = match keys {
            Some(_) => theme.foreground,
            None => theme.muted_foreground,
        };
        let clear = keys.is_some().then(|| {
            icon_button("clear-keys", IconName::Close, "Clear")
                .xsmall()
                .tab_stop(false)
                .on_click(cx.listener(|field, _, _, cx| field.set(None, cx)))
        });
        h_flex()
            .id(self.id)
            .test_support()
            .role(Role::TextInput)
            .aria_label("Keys")
            .aria_value(keys.clone().unwrap_or_default())
            .track_focus(&self.focus_handle)
            .h(HEIGHT)
            .w_full()
            .px_2()
            .justify_between()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .text_color(color)
            .when(self.focus_handle.is_focused(window), |field| {
                field.focus_ring_style(window, cx)
            })
            .child(keys.unwrap_or("Press keys".into()))
            .children(clear)
    }
}

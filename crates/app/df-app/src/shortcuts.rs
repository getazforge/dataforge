//! Key bindings on the chords of the keymap.

use std::rc::Rc;

use df_core::keymap::{Action, Chord, Key, Keymap};
use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate};

/// Binds `does`, in the key context `context`, to the keymap's chord for `action`,
/// if it has one.
pub fn bind(action: Action, does: impl gpui_kit::Action, context: &str, cx: &mut App) {
    let Some(chord) = Keymap::base().chord(action) else {
        return;
    };
    let context = KeyBindingContextPredicate::parse(context).ok().map(Rc::new);
    let binding = KeyBinding::load(&keystroke(chord), Box::new(does), context, false, None, cx);
    // Every chord of a keymap is a keystroke GPUI can parse.
    if let Ok(binding) = binding {
        cx.bind_keys([binding]);
    }
}

/// The chord as GPUI writes a keystroke.
pub fn keystroke(chord: Chord) -> String {
    let held = [
        // Ctrl, or Command on macOS, where text fields keep Ctrl to move the caret.
        (chord.ctrl, "secondary-"),
        (chord.alt, "alt-"),
        (chord.shift, "shift-"),
    ];
    let mut keystroke: String = held
        .iter()
        .filter_map(|(held, name)| held.then_some(*name))
        .collect();
    match chord.key {
        Key::Char(c) => keystroke.extend(c.to_lowercase()),
        Key::Function(n) => keystroke.push_str(&format!("f{n}")),
        Key::Enter => keystroke.push_str("enter"),
        Key::Insert => keystroke.push_str("insert"),
    }
    keystroke
}

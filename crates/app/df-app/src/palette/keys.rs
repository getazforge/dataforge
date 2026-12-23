//! The two shortcuts that open the palette, on the chords of the keymap.

use std::rc::Rc;

use df_core::keymap::{Action, Chord, Key, Keymap};
use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate, actions};

actions!(palette, [OpenCommands, OpenObjects]);

/// The key context of the element that handles both.
pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    bind(Action::FindAction, OpenCommands, cx);
    bind(Action::FindObject, OpenObjects, cx);
}

/// Binds `opens` to the keymap's chord for `action`, if it has one.
fn bind(action: Action, opens: impl gpui_kit::Action, cx: &mut App) {
    let Some(chord) = Keymap::base().chord(action) else {
        return;
    };
    let context = KeyBindingContextPredicate::parse(CONTEXT).ok().map(Rc::new);
    let binding = KeyBinding::load(&keystroke(chord), Box::new(opens), context, false, None, cx);
    // Every chord of a keymap is a keystroke GPUI can parse.
    if let Ok(binding) = binding {
        cx.bind_keys([binding]);
    }
}

/// The chord as GPUI writes a keystroke.
pub(super) fn keystroke(chord: Chord) -> String {
    let held = [
        (chord.ctrl, "ctrl-"),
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

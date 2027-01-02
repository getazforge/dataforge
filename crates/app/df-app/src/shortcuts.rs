//! Key bindings on the user's keymap, which follow it when it changes.

use std::rc::Rc;

use df_core::keymap::{Action, Chord, Key, Shortcut};
use gpui_kit::{
    App, Global, KeyBinding, KeyBindingContextPredicate, KeyBindingMetaIndex, Keystroke, Modifiers,
};

use crate::preferences;

/// Marks the bindings of the keymap among those that never change.
const OF_KEYMAP: KeyBindingMetaIndex = KeyBindingMetaIndex(0);

/// What was asked of [`bind`].
#[derive(Default)]
struct Bound(Vec<Binding>);

struct Binding {
    action: Action,
    does: Box<dyn gpui_kit::Action>,
    context: &'static str,
}

impl Global for Bound {}

/// Binds `does`, in the key context `context`, to the user's keys for `action`, now and
/// after each change to them. Says whether it is the first time that is asked.
pub fn bind(
    action: Action,
    does: impl gpui_kit::Action,
    context: &'static str,
    cx: &mut App,
) -> bool {
    let bound = &mut cx.default_global::<Bound>().0;
    let again = |binding: &Binding| binding.context == context && binding.does.partial_eq(&does);
    if bound.iter().any(again) {
        return false;
    }
    let binding = Binding {
        action,
        does: Box::new(does),
        context,
    };
    let key = key_binding(&binding, cx);
    cx.default_global::<Bound>().0.push(binding);
    cx.bind_keys(key);
    true
}

/// Has the bindings follow the keymap, which changed.
pub fn rebind(cx: &mut App) {
    let bindings = cx.key_bindings();
    let bindings = bindings.borrow();
    let others = bindings.bindings();
    let mut keys: Vec<KeyBinding> = others
        .filter(|binding| binding.meta() != Some(OF_KEYMAP))
        .cloned()
        .collect();
    drop(bindings);
    if let Some(Bound(bound)) = cx.try_global() {
        keys.extend(bound.iter().filter_map(|binding| key_binding(binding, cx)));
    }
    cx.clear_key_bindings();
    cx.bind_keys(keys);
}

fn key_binding(binding: &Binding, cx: &App) -> Option<KeyBinding> {
    let shortcut = preferences::keymap(cx).shortcut(binding.action)?;
    let does = binding.does.boxed_clone();
    let key = load(&keystrokes(shortcut), does, binding.context, cx)?;
    Some(key.with_meta(OF_KEYMAP))
}

/// Binds `does`, in the key context `context`, to a keystroke that can hold `secondary-`:
/// Command on macOS and Ctrl elsewhere. `KeyBinding::new` does not take it.
pub fn bind_keystroke(keystroke: &str, does: impl gpui_kit::Action, context: &str, cx: &mut App) {
    let binding = load(keystroke, Box::new(does), context, cx);
    cx.bind_keys(binding);
}

/// `None` for keys GPUI cannot parse, which the app has none of.
fn load(
    keystrokes: &str,
    does: Box<dyn gpui_kit::Action>,
    context: &str,
    cx: &App,
) -> Option<KeyBinding> {
    let context = KeyBindingContextPredicate::parse(context).ok().map(Rc::new);
    KeyBinding::load(keystrokes, does, context, false, None, cx).ok()
}

/// The shortcut as GPUI writes it: a keystroke, or two apart.
pub fn keystrokes(shortcut: Shortcut) -> String {
    let strokes: Vec<String> = shortcut.strokes().map(keystroke).collect();
    strokes.join(" ")
}

fn keystroke(chord: Chord) -> String {
    let held = [
        // The Control key of macOS, which no chord of another system holds.
        (chord.control, "ctrl-"),
        // Command on macOS, where text fields keep Ctrl to move the caret.
        (chord.ctrl, "secondary-"),
        (chord.alt, "alt-"),
        (chord.shift, "shift-"),
    ];
    let held = held.iter().filter_map(|(held, name)| held.then_some(*name));
    let key = chord.key.to_string().to_lowercase();
    held.chain([key.as_str()]).collect()
}

/// The chord that was pressed; `None` for one the keymap cannot hold, such as Tab or one
/// with the Windows key.
pub fn pressed(keystroke: &Keystroke, cx: &App) -> Option<Chord> {
    let held = keystroke.modifiers;
    let ctrl = held.secondary(cx);
    // Elsewhere Control is the key `ctrl` already stands for.
    let control = held.control && cx.platform_info().is_mac();
    let mut kept = Modifiers {
        control,
        alt: held.alt,
        shift: held.shift,
        ..Modifiers::none()
    };
    if ctrl {
        kept |= Modifiers::secondary_key(cx);
    }
    let key = Key::from_name(&keystroke.key)?;
    (held == kept).then_some(Chord {
        ctrl,
        control,
        alt: held.alt,
        shift: held.shift,
        key,
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{OperatingSystem, TestAppContext};

    use super::*;

    #[gpui_kit::test]
    fn the_control_key_is_one_of_its_own_only_on_macos(cx: &mut TestAppContext) {
        let control = Chord::control(Key::Space);
        let ctrl = Chord::ctrl(Key::Space);
        let typed = Keystroke::parse("ctrl-space").expect("a keystroke");
        for (os, chord) in [
            (OperatingSystem::Mac, control),
            (OperatingSystem::Linux, ctrl),
        ] {
            let mut platform = cx.update(|cx| cx.platform_info());
            platform.os = os;
            cx.set_platform_info(platform);
            assert_eq!(cx.update(|cx| pressed(&typed, cx)), Some(chord));
        }
        assert_eq!(keystroke(control), "ctrl-space");
        assert_eq!(keystroke(ctrl), "secondary-space");
    }
}

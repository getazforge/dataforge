//! The window's shortcuts, on the chords of the keymap: the palette's two, the settings
//! tab's and the one that quits.

use df_core::keymap::Action;
use gpui_kit::{App, actions};

use crate::shortcuts::bind;
#[cfg(test)]
pub(super) use crate::shortcuts::keystroke;

actions!(palette, [OpenCommands, OpenObjects, OpenSettings, Quit]);

/// The key context of the element that handles them.
pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    bind(Action::FindAction, OpenCommands, CONTEXT, cx);
    bind(Action::FindObject, OpenObjects, CONTEXT, cx);
    bind(Action::Settings, OpenSettings, CONTEXT, cx);
    bind(Action::Quit, Quit, CONTEXT, cx);
    // The keymap has no Command key, and there every application quits with it.
    #[cfg(target_os = "macos")]
    cx.bind_keys([gpui_kit::KeyBinding::new("cmd-q", Quit, Some(CONTEXT))]);
}

//! The two shortcuts that open the palette, on the chords of the keymap.

use df_core::keymap::Action;
use gpui_kit::{App, actions};

use crate::shortcuts::bind;
#[cfg(test)]
pub(super) use crate::shortcuts::keystroke;

actions!(palette, [OpenCommands, OpenObjects]);

/// The key context of the element that handles both.
pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    bind(Action::FindAction, OpenCommands, CONTEXT, cx);
    bind(Action::FindObject, OpenObjects, CONTEXT, cx);
}

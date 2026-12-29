//! The explorer's shortcuts, on the chords of the keymap.

use df_core::keymap::Action;
use gpui_kit::{App, actions};

use crate::palette;
use crate::shortcuts::bind;

actions!(explorer, [New, Refresh, OpenData, EditTable]);

/// The key context of the element that handles them.
pub(super) const CONTEXT: &str = "Explorer";

pub fn bind_keys(cx: &mut App) {
    bind(Action::New, New, CONTEXT, cx);
    bind(Action::Refresh, Refresh, CONTEXT, cx);
    bind(Action::OpenData, OpenData, CONTEXT, cx);
    // A click on a table opens its data, which takes the focus: from there the shortcut
    // still is about the table selected in the tree.
    bind(Action::EditTable, EditTable, palette::CONTEXT, cx);
}

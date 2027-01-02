//! The window's shortcuts, on the chords of the keymap: the palette's two, the settings
//! tab's, the one that quits and the tool windows'.

use df_core::keymap::Action;
use gpui_kit::{App, actions};

use crate::shortcuts::bind;
#[cfg(test)]
pub(super) use crate::shortcuts::keystrokes;
use crate::tool_window;

actions!(palette, [OpenCommands, OpenObjects, Quit]);

/// Opens the settings on this page, or as they were left.
#[derive(Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = palette, no_json)]
pub struct OpenSettings(pub Option<&'static str>);

/// The key context of the element that handles them.
pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    // Before the others: of two commands on the same keys the later one wins, and keys the
    // user gave another command before these had any stay that command's.
    tool_window::bind_keys(CONTEXT, cx);
    bind(Action::FindAction, OpenCommands, CONTEXT, cx);
    bind(Action::FindObject, OpenObjects, CONTEXT, cx);
    bind(Action::Settings, OpenSettings(None), CONTEXT, cx);
    bind(Action::Quit, Quit, CONTEXT, cx);
}

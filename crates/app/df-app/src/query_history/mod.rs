//! The statements the consoles ran, and the popup that pastes one back. The app
//! keeps one history, which every console records into; `saved_tabs` keeps it from
//! one run of the app to the next.

mod popup;
#[cfg(test)]
mod tests;

use gpui_kit::*;

pub use popup::{HistoryDialog, open};

actions!(query_history, [ShowQueryHistory]);

/// The key context of the console, which opens the popup.
pub const CONTEXT: &str = "Console";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "secondary-alt-e",
        ShowQueryHistory,
        Some(CONTEXT),
    )]);
}

//! A plan as the server wrote it: read-only text, unwrapped so that the indentation
//! that shows the plan's shape survives.

#[cfg(test)]
mod tests;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::*;

/// The text of one plan. Each plan gets its own, so none keeps the scroll or the
/// selection of the one before.
pub(super) fn text_state<T>(
    text: String,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(window, cx)
            .language("text")
            .line_number(false)
            .folding(false)
            .soft_wrap(false)
            .default_value(text)
    })
}

pub(super) fn text_view(state: &Entity<EditorState>, cx: &App) -> impl IntoElement {
    div()
        .size_full()
        .text_sm()
        .font_family(cx.theme().mono_font_family.clone())
        .child(
            Editor::new(state)
                .readonly(true)
                .bordered(false)
                .aria_label("Plan")
                .size_full(),
        )
}

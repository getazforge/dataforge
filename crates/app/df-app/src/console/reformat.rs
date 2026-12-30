//! Reformat code: the selection, or else the whole text, in the code style of
//! the settings, as one step of the editor's undo history.

use df_core::keymap::Action;
use df_sql::Dialect;
use df_sql::format::{self, Style};
use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use super::ConsolePanel;
use crate::preferences;
use crate::query_history::CONTEXT;
use crate::shortcuts;

actions!(console, [Reformat]);

/// Every console asks for the binding, and the first one makes it.
pub(super) fn bind_keys(cx: &mut App) {
    let bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&Reformat)
        .next()
        .is_some();
    if !bound {
        shortcuts::bind(Action::ReformatCode, Reformat, CONTEXT, cx);
    }
}

impl ConsolePanel {
    pub(super) fn reformat(&mut self, _: &Reformat, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialect) = self.dialect() else {
            return;
        };
        let style = preferences::get(cx).code_style();
        let reformatted = |text: &str| reformatted(dialect, text, &style);
        self.editor.update(cx, |editor, cx| {
            if editor.selected_range().is_empty() {
                reformat_all(editor, reformatted, window, cx);
            } else {
                reformat_selection(editor, reformatted, window, cx);
            }
        });
    }
}

fn reformat_all(
    editor: &mut EditorState,
    reformatted: impl Fn(&str) -> String,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let before = editor.value();
    let after = reformatted(&before);
    if after == before.as_ref() {
        return;
    }
    let caret = same_place(editor.cursor(), &before, &after);
    editor.replace_all(after, window, cx);
    editor.set_selected_range(caret..caret, cx);
}

/// Leaves the selection over the reformatted text.
fn reformat_selection(
    editor: &mut EditorState,
    reformatted: impl Fn(&str) -> String,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let selection = editor.selected_range();
    let before = editor.selected_value();
    let after = reformatted(&before);
    if after == before.as_ref() {
        return;
    }
    let reversed = editor.is_selection_reversed();
    let replaced = selection.start..selection.start + after.len();
    // Drops any other cursor first: `replace` would write at each one.
    editor.set_selected_range_with_direction(selection, reversed, cx);
    editor.replace(after, window, cx);
    editor.set_selected_range_with_direction(replaced, reversed, cx);
}

/// `text` reformatted between the blanks around it. The formatter drops those, and
/// a selected line would join its neighbour.
fn reformatted(dialect: Dialect, text: &str, style: &Style) -> String {
    let start = text.len() - text.trim_start().len();
    let end = text.trim_end().len();
    if start >= end {
        return text.to_owned();
    }
    let body = format::reformat(dialect, &text[start..end], style);
    [&text[..start], &body, &text[end..]].concat()
}

/// Where the caret at `offset` of `before` goes in `after`. Only blanks and the case
/// of keywords differ, so the other characters are counted: the caret stays in front
/// of the one it was in front of, or else behind the one it followed.
fn same_place(offset: usize, before: &str, after: &str) -> usize {
    if offset >= before.len() {
        return after.len();
    }
    let shown = |c: char| !c.is_whitespace();
    let passed = before[..offset].chars().filter(|c| shown(*c)).count();
    let mut characters = after.char_indices().filter(|(_, c)| shown(*c));
    let place = if before[offset..].starts_with(shown) {
        characters.nth(passed).map(|(at, _)| at)
    } else {
        passed
            .checked_sub(1)
            .and_then(|last| characters.nth(last))
            .map(|(at, c)| at + c.len_utf8())
    };
    place.unwrap_or(0)
}

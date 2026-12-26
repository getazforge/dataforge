//! Comment, duplicate, join and change the case of lines. The core edits a copy of
//! the text, and the editor takes the result as one step of its undo history.

use std::ops::Range;

use df_core::editor::Buffer;
use df_core::keymap::Action;
use df_driver_api::Engine;
use df_sql::Dialect;
use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use super::ConsolePanel;
use crate::query_history::CONTEXT;
use crate::shortcuts;

actions!(
    console,
    [ToggleLineComment, DuplicateLine, JoinLines, ToggleCase]
);

/// Every console asks for the bindings, and the first one makes them.
pub(super) fn bind_keys(cx: &mut App) {
    let bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&ToggleLineComment)
        .next()
        .is_some();
    if !bound {
        shortcuts::bind(Action::ToggleLineComment, ToggleLineComment, CONTEXT, cx);
        shortcuts::bind(Action::DuplicateLine, DuplicateLine, CONTEXT, cx);
        shortcuts::bind(Action::JoinLines, JoinLines, CONTEXT, cx);
        shortcuts::bind(Action::ToggleCase, ToggleCase, CONTEXT, cx);
    }
}

impl ConsolePanel {
    pub(super) fn toggle_line_comment(
        &mut self,
        _: &ToggleLineComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialect = dialect(self.backend.engine());
        self.edit_buffer(|buffer| buffer.toggle_line_comment(dialect), window, cx);
    }

    pub(super) fn duplicate(
        &mut self,
        _: &DuplicateLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_buffer(Buffer::duplicate, window, cx);
    }

    pub(super) fn join_lines(
        &mut self,
        _: &JoinLines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_buffer(Buffer::join_lines, window, cx);
    }

    pub(super) fn toggle_case(
        &mut self,
        _: &ToggleCase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_buffer(Buffer::toggle_case, window, cx);
    }

    fn edit_buffer(
        &mut self,
        edit: impl FnOnce(&mut Buffer),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| apply(editor, edit, window, cx));
    }
}

/// Runs `edit` on the editor's text and selections, and writes back what it leaves.
fn apply(
    editor: &mut EditorState,
    edit: impl FnOnce(&mut Buffer),
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let before = editor.value();
    // The active selection comes first; the buffer wants them in text order.
    let selections = editor.selections();
    let mut ordered = selections.clone();
    ordered.sort_by_key(|(range, _)| range.start);
    let mut buffer = Buffer::new(before.to_string());
    if !buffer.select_each(ordered.iter().map(|(range, _)| range.clone()).collect()) {
        return;
    }
    edit(&mut buffer);
    if buffer.text() == before.as_ref() {
        return;
    }
    let active = ordered.iter().position(|one| *one == selections[0]);
    let after = for_editor(buffer.selections(), &ordered, active.unwrap_or(0));
    let (lines, written) = changed_lines(&before, buffer.text());
    let start = before[..lines.start].encode_utf16().count();
    let end = start + before[lines].encode_utf16().count();
    // Moving the cursor, even to where it is, keeps the undo history from adding this
    // edit to the typing before it.
    editor.set_selections(selections, cx);
    // Unlike `replace_all` this keeps the scroll position, and unlike `replace` one
    // undo brings back the selection from before.
    editor.replace_text_in_range(Some(start..end), written, window, cx);
    // This also closes the completion menu that the replacement may ask for.
    editor.set_selections(after, cx);
}

/// The whole lines of `before` that differ in `after`, and what `after` has there.
/// Whole lines, because the editor would close a bracket inserted on its own.
fn changed_lines<'a>(before: &str, after: &'a str) -> (Range<usize>, &'a str) {
    let same_start: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let same_end: usize = before[same_start..]
        .chars()
        .rev()
        .zip(after[same_start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let start = before[..same_start].rfind('\n').map_or(0, |at| at + 1);
    let changed = before.len() - same_end;
    let end = before[changed..]
        .find('\n')
        .map_or(before.len(), |at| changed + at);
    let after_end = after.len() - (before.len() - end);
    (start..end, &after[start..after_end])
}

/// The buffer's selections as the editor takes them, the active one first. When none
/// was added or dropped, each keeps the direction it had `before`.
fn for_editor(
    after: &[Range<usize>],
    before: &[(Range<usize>, bool)],
    active: usize,
) -> Vec<(Range<usize>, bool)> {
    let same = after.len() == before.len();
    let mut selections: Vec<_> = after
        .iter()
        .enumerate()
        .map(|(at, range)| (range.clone(), same && before[at].1))
        .collect();
    if same {
        selections.swap(0, active);
    }
    selections
}

/// The dialect whose comments `engine` reads.
fn dialect(engine: Engine) -> Dialect {
    match engine {
        Engine::MySql | Engine::MariaDb => Dialect::MySql,
        Engine::Sqlite => Dialect::Sqlite,
        Engine::SqlServer => Dialect::SqlServer,
        // The other two have no SQL console to speak of.
        Engine::Postgres | Engine::MongoDb | Engine::Redis => Dialect::Postgres,
    }
}

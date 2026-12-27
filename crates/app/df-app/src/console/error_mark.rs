//! Underlines where the server says a run's statement failed, until the text is edited
//! or the next run starts.

use std::ops::Range;

use df_core::StatementResult;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSet, DiagnosticSeverity};
use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::*;

use super::ConsolePanel;
use super::unknown_tables::escape;
use crate::backend::RunReport;

/// What tells the server's marks from the console's own.
const SOURCE: &str = "server";

/// Replaces the server's marks, or else all the others, with `added`.
pub(super) fn replace_marks(
    diagnostics: &mut DiagnosticSet,
    from_server: bool,
    added: impl IntoIterator<Item = Diagnostic>,
) {
    let mut marks: Vec<Diagnostic> = diagnostics
        .iter()
        .filter(|entry| (entry.source.as_deref() == Some(SOURCE)) != from_server)
        .map(|entry| entry.diagnostic.clone())
        .collect();
    marks.extend(added);
    // The set is searched as a tree ordered by where each mark starts.
    marks.sort_by_key(|mark| (mark.range.start.line, mark.range.start.character));
    diagnostics.clear();
    diagnostics.extend(marks);
}

impl ConsolePanel {
    /// `answer`, once the console has marked where it says `sql` failed. `sql` is what
    /// is being run, from byte `offset` of the editor's text.
    pub(super) fn marking(
        &mut self,
        sql: &str,
        offset: usize,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<RunReport, String>> + 'static {
        self.runs += 1;
        let run = self.runs;
        self.editor.update(cx, |editor, cx| show(editor, None, cx));
        let text = self.editor.read(cx).value();
        // Several selections are sent joined, which is nowhere in the text.
        let in_text = text.get(offset..).is_some_and(|rest| rest.starts_with(sql));
        let this = cx.weak_entity();
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            let failed = answer.as_ref().ok().and_then(|report| {
                let mut statements = report.run.statements.iter();
                statements.find_map(failure)
            });
            if let Some((range, message)) = failed.filter(|_| in_text) {
                // A closed console has nothing left to mark.
                let _ = this.update(&mut cx, |this, cx| {
                    // The position is of no use in a text edited since, and a newer
                    // run has its own.
                    if this.runs == run && this.editor.read(cx).value() == text {
                        let range = offset + range.start..offset + range.end;
                        this.editor
                            .update(cx, |editor, cx| show(editor, Some((range, message)), cx));
                    }
                });
            }
            answer
        }
    }
}

/// Makes `mark`, a byte range and its hover text, the server's only one.
fn show(
    editor: &mut EditorState,
    mark: Option<(Range<usize>, String)>,
    cx: &mut Context<EditorState>,
) {
    let rope = editor.text().clone();
    let Some(diagnostics) = editor.diagnostics_mut() else {
        return;
    };
    let mark = mark.map(|(range, message)| {
        let range = rope.offset_to_position(range.start)..rope.offset_to_position(range.end);
        Diagnostic::new(range, message)
            .with_severity(DiagnosticSeverity::Error)
            .with_source(SOURCE)
    });
    replace_marks(diagnostics, true, mark);
    cx.notify();
}

/// The bytes to underline, counted as the statement's span is, and the server's words,
/// if the statement failed at a position the server gave.
fn failure(result: &StatementResult) -> Option<(Range<usize>, String)> {
    let error = result.outcome.as_ref().err()?.driver_error()?;
    let range = token_at(&result.sql, error.position?)?;
    let start = result.span.start;
    // The popover renders Markdown.
    let message = escape(&error.to_string());
    Some((start + range.start..start + range.end, message))
}

/// The word at the 1-based character `position` of `sql`, or the one character there.
/// A position past the end, where the server missed more text, gives the last one.
fn token_at(sql: &str, position: u32) -> Option<Range<usize>> {
    let index = usize::try_from(position).ok()?.checked_sub(1)?;
    let (start, first) = sql
        .char_indices()
        .nth(index)
        .or_else(|| sql.char_indices().next_back())?;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let rest = &sql[start..];
    let word = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
    let length = if word == 0 { first.len_utf8() } else { word };
    Some(start..start + length)
}

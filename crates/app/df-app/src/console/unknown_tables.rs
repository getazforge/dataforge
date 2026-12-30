//! Underlines the tables the console's SQL names that their schema does not have,
//! judged from the schemas the explorer has loaded. Nothing is read from the server.

use df_core::diagnostics::{UnknownTable, unknown_tables_in};
use df_core::schema::dialect_of;
use df_sql::Dialect;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{EditorState, InputEvent, RopeExt};
use gpui_kit::*;

use super::ConsolePanel;
use super::error_mark::replace_marks;
use crate::backend::{Backend, SourceKey};
use crate::explorer::ExplorerPanel;

/// Marks the editor's text now, and again whenever it or the loaded schemas change.
/// `None` without a source, and on SQLite, MongoDB and Redis.
pub(super) fn watch(
    editor: &Entity<EditorState>,
    explorer: &Entity<ExplorerPanel>,
    backend: &Backend,
    cx: &mut Context<ConsolePanel>,
) -> Option<[Subscription; 2]> {
    let dialect = dialect_of(backend.source().ok()?.engine).ok()?;
    if dialect == Dialect::Sqlite {
        return None;
    }
    let source = backend.key();
    mark(editor, explorer, source, dialect, cx);
    let typed = {
        let explorer = explorer.clone();
        cx.subscribe(editor, move |_, editor, event: &InputEvent, cx| {
            // The editor drops its marks on every edit.
            if matches!(event, InputEvent::Change) {
                mark(&editor, &explorer, source, dialect, cx);
            }
        })
    };
    let listed = {
        let editor = editor.clone();
        cx.observe(explorer, move |_, explorer, cx| {
            mark(&editor, &explorer, source, dialect, cx)
        })
    };
    Some([typed, listed])
}

/// Replaces the marks of unknown tables with those of the editor's current text.
fn mark(
    editor: &Entity<EditorState>,
    explorer: &Entity<ExplorerPanel>,
    source: SourceKey,
    dialect: Dialect,
    cx: &mut App,
) {
    let text = editor.read(cx).value();
    let explorer = explorer.read(cx);
    let schemas: Vec<_> = explorer.schemas(source).collect();
    let unknown = unknown_tables_in(dialect, &text, &schemas);
    editor.update(cx, |editor, cx| {
        let rope = editor.text().clone();
        let Some(diagnostics) = editor.diagnostics_mut() else {
            return;
        };
        let marks = unknown.into_iter().map(|table| {
            let range =
                rope.offset_to_position(table.span.start)..rope.offset_to_position(table.span.end);
            Diagnostic::new(range, message(&table)).with_severity(DiagnosticSeverity::Error)
        });
        replace_marks(diagnostics, false, marks);
        cx.notify();
    });
}

/// The hover text. The popover renders it as Markdown, so the names are escaped.
fn message(table: &UnknownTable) -> String {
    format!(
        "Table \"{}\" not found in schema \"{}\"",
        escape(&table.name),
        escape(&table.schema)
    )
}

pub(super) fn escape(name: &str) -> String {
    name.chars()
        .flat_map(|c| {
            let special = matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '~' | '&');
            special.then_some('\\').into_iter().chain([c])
        })
        .collect()
}

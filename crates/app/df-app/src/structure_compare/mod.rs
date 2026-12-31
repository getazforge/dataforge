//! The structure compare, a window: two schemas of a source as trees side by side, what
//! differs between them, and the script that turns the target into the origin. It opens the
//! script in a console, or runs it once it is confirmed.

mod picker;
mod rows;
#[cfg(test)]
pub(crate) mod tests;
mod tree;
mod view;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::schema::dialect_of;
use df_core::{Comparison, ScriptConfirmation};
use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use crate::backend::{Backend, StructureRequest};
use crate::console::Script;
use crate::highlighter::highlight;
use crate::production;
use crate::windows::CloseRequested;
pub use picker::pick_target;
use rows::Row;

/// The script ran in this schema.
pub struct StructureApplied(pub String);

/// The script is to be opened in a console.
pub struct ScriptRequested(pub Script);

enum Reading {
    Comparing { _under_way: Comparing },
    Stopped,
    Failed(SharedString),
    Done(Comparison),
}

/// A compare under way, which ends on the server when this is dropped.
struct Comparing {
    cancel: Arc<AtomicBool>,
    _answer: Task<()>,
}

impl Drop for Comparing {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What is shown under the trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Foot {
    Script,
    Ddl,
}

pub struct StructureCompare {
    backend: Backend,
    origin: String,
    target: String,
    reading: Reading,
    rows: Vec<Row>,
    /// The position in `rows` of the selected one.
    selected: usize,
    /// The tables whose columns and indexes are shown.
    expanded: HashSet<String>,
    show_identical: bool,
    /// Whether the script may drop tables, columns and indexes.
    drops: bool,
    foot: Foot,
    script: Entity<EditorState>,
    /// The selected table as each side has it.
    ddl: [Entity<EditorState>; 2],
    /// Whether the script has anything to run.
    has_script: bool,
    running: bool,
    /// Why the server refused the script.
    error: Option<SharedString>,
    scroll: UniformListScrollHandle,
    tree_focus: FocusHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<CloseRequested> for StructureCompare {}

impl EventEmitter<StructureApplied> for StructureCompare {}

impl EventEmitter<ScriptRequested> for StructureCompare {}

impl StructureCompare {
    pub fn new(
        backend: Backend,
        origin: String,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dialect = dialect_of(backend.engine()).ok();
        let mut editor = || {
            cx.new(|cx| {
                let mut editor = EditorState::new(window, cx)
                    .line_number(false)
                    .folding(false)
                    .soft_wrap(false);
                highlight(&mut editor, dialect, cx);
                editor
            })
        };
        let (script, ddl) = (editor(), [editor(), editor()]);
        let mut compare = Self {
            backend,
            origin,
            target,
            reading: Reading::Stopped,
            rows: Vec::new(),
            selected: 0,
            expanded: HashSet::new(),
            show_identical: false,
            drops: false,
            foot: Foot::Script,
            script,
            ddl,
            has_script: false,
            running: false,
            error: None,
            scroll: UniformListScrollHandle::new(),
            tree_focus: cx.focus_handle(),
            focus_handle: cx.focus_handle(),
        };
        compare.compare(window, cx);
        compare
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    fn comparison(&self) -> Option<&Comparison> {
        match &self.reading {
            Reading::Done(comparison) => Some(comparison),
            _ => None,
        }
    }

    /// Reads both schemas, in place of what was read before.
    fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let answer = self.backend.compare_structure(StructureRequest {
            origin: self.origin.clone(),
            target: self.target.clone(),
            cancel: cancel.clone(),
        });
        let answer = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let read = match answer {
                    Ok(comparison) => Reading::Done(comparison),
                    Err(error) => Reading::Failed(error.into()),
                };
                this.set_reading(read, window, cx);
            });
        });
        let _under_way = Comparing {
            cancel,
            _answer: answer,
        };
        self.set_reading(Reading::Comparing { _under_way }, window, cx);
    }

    fn set_reading(&mut self, reading: Reading, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = reading;
        self.error = None;
        self.selected = 0;
        self.expanded = self.comparison().map(rows::changed).unwrap_or_default();
        self.show_rows(window, cx);
        self.show_script(window, cx);
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_reading(Reading::Stopped, window, cx);
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.origin, &mut self.target);
        self.compare(window, cx);
    }

    /// Makes the rows again. The selection stays on its object, or goes to its table.
    fn show_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.rows.get(self.selected).cloned();
        self.rows = self.comparison().map_or_else(Vec::new, |comparison| {
            rows::rows(comparison, &self.expanded, self.show_identical)
        });
        let position = |wanted: &dyn Fn(&Row) -> bool| self.rows.iter().position(wanted);
        let kept = before.and_then(|before| {
            position(&|row| row.is(&before))
                .or_else(|| position(&|row| row.table.is_some() && row.table == before.table))
        });
        self.selected = kept.unwrap_or(0);
        self.show_ddl(window, cx);
    }

    fn confirmation(&self) -> Option<ScriptConfirmation> {
        self.comparison()?.confirmation(self.drops)
    }

    fn show_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let confirmation = self.confirmation();
        self.has_script = confirmation.is_some();
        let script = confirmation.map_or_else(String::new, |shown| shown.script().to_owned());
        self.script
            .update(cx, |editor, cx| editor.set_value(script, window, cx));
        cx.notify();
    }

    fn show_ddl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scripts = self.comparison().and_then(|comparison| {
            let table = self.rows.get(self.selected)?.table?;
            Some(comparison.table_scripts(comparison.tables.get(table)?))
        });
        for (editor, script) in self.ddl.iter().zip(scripts.unwrap_or_default()) {
            editor.update(cx, |editor, cx| {
                editor.set_value(script.unwrap_or_default(), window, cx);
            });
        }
        cx.notify();
    }

    fn open_in_console(&mut self, cx: &mut Context<Self>) {
        let Some(confirmation) = self.confirmation().filter(|_| !self.running) else {
            return;
        };
        cx.emit(ScriptRequested(Script {
            title: Some(format!("{}.sql", self.target).into()),
            text: confirmation.script().to_owned(),
        }));
    }

    /// Runs the script shown, once it is confirmed.
    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirmation) = self.confirmation().filter(|_| !self.running) else {
            return;
        };
        let (source, engine) = (self.backend.source_name(), self.backend.engine());
        let question = production::script_question(&source, engine, confirmation.script(), cx);
        let compare = cx.entity();
        let run = move |window: &mut Window, cx: &mut App| {
            compare.update(cx, |compare, cx| compare.send(window, cx));
        };
        production::ask(question, run, window, cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirmation) = self.confirmation() else {
            return;
        };
        let answer = self.backend.run_script(confirmation);
        self.running = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                match answer {
                    Ok(()) => cx.emit(StructureApplied(this.target.clone())),
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancel asks the server to stop a running script, and otherwise closes the window.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.backend.stop_action();
        } else {
            cx.emit(CloseRequested);
        }
    }
}

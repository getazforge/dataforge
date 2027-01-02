//! The table designer, a window: the table as a tree on the left, the form of the selected
//! node on the right, and the script that creates or changes it below. It runs the script
//! and stays as it is when the server refuses it.

mod catalog;
mod columns_grid;
#[cfg(test)]
mod console_tests;
#[cfg(test)]
mod edit_tests;
mod foreign_key;
mod form;
mod identity;
#[cfg(test)]
mod identity_tests;
mod panes;
#[cfg(test)]
pub(crate) mod tests;
mod tree;
mod view;

use df_core::{CoreError, Part, ScriptConfirmation, TableChange, TableDraft};
use df_driver_api::Engine;
use gpui_kit::*;

use crate::backend::Backend;
use crate::console::Script;
use crate::production::{self, Question};
use crate::windows::{CloseRequested, ScriptRequested};
use catalog::Catalog;
use form::{Form, Slot};

/// The table is on the server as designed, in this schema.
pub struct TableApplied(pub String);

/// Which table a designer is for.
#[derive(Clone, Debug)]
pub enum Target {
    New,
    /// One of the server, with a part of the kind `add` to fill in.
    Table {
        name: String,
        add: Option<Part>,
    },
}

/// A node of the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Table,
    Folder(Part),
    Item(Part, usize),
    /// One of the server's table that the draft no longer has, by its position there.
    Removed(Part, usize),
}

/// Whether there is a table to design yet.
enum Reading {
    Done,
    /// A part asked for before the table was read.
    Loading(Option<Part>),
    Failed(SharedString),
}

pub struct TableDesigner {
    backend: Backend,
    engine: Engine,
    reading: Reading,
    draft: TableDraft,
    /// The draft as it was opened, to tell whether closing would lose anything.
    opened: TableDraft,
    selected: Node,
    form: Form,
    catalog: Catalog,
    preview_open: bool,
    running: bool,
    /// Why the server refused the script.
    error: Option<SharedString>,
    tree_focus: FocusHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<CloseRequested> for TableDesigner {}

impl EventEmitter<TableApplied> for TableDesigner {}

impl EventEmitter<ScriptRequested> for TableDesigner {}

impl TableDesigner {
    /// The table of `target` in `schema`, on the source of `backend`.
    pub fn new(
        backend: Backend,
        schema: &str,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut draft = TableDraft::new(schema);
        let reading = match &target {
            Target::New => Reading::Done,
            Target::Table { name, add } => {
                draft.name.clone_from(name);
                Reading::Loading(*add)
            }
        };
        let mut designer = Self {
            engine: backend.engine(),
            backend,
            reading,
            opened: draft.clone(),
            draft,
            selected: Node::Table,
            form: Form::default(),
            catalog: Catalog::default(),
            preview_open: true,
            running: false,
            error: None,
            tree_focus: cx.focus_handle(),
            focus_handle: cx.focus_handle(),
        };
        designer.load_catalog(window, cx);
        match target {
            Target::New => designer.open_form(window, cx),
            Target::Table { name, .. } => designer.read_table(&name, window, cx),
        }
        designer
    }

    fn read_table(&mut self, table: &str, window: &mut Window, cx: &mut Context<Self>) {
        let schema = self.draft.schema.clone();
        let definition = self.backend.table_definition(&schema, table);
        let table = table.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let definition = definition.await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let draft = definition.and_then(|definition| {
                    TableDraft::of_table(this.engine, &schema, &table, definition)
                        .map_err(|refusal| refusal.to_string())
                });
                this.read(draft, window, cx);
            });
        })
        .detach();
    }

    fn read(
        &mut self,
        draft: Result<TableDraft, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let add = match self.reading {
            Reading::Loading(add) => add,
            Reading::Done | Reading::Failed(_) => None,
        };
        match draft {
            Ok(draft) => {
                self.opened = draft.clone();
                self.draft = draft;
                self.reading = Reading::Done;
                self.open_form(window, cx);
                self.focus(window, cx);
                if let Some(part) = add {
                    self.add_part(part, window, cx);
                    // Nothing typed yet, nothing to lose.
                    self.opened = self.draft.clone();
                }
            }
            Err(why) => self.reading = Reading::Failed(why.into()),
        }
        cx.notify();
    }

    /// Adds a part of this kind to fill in; a table has one primary key, which is shown
    /// when it is there already.
    pub fn add_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.reading {
            Reading::Loading(add) => return *add = Some(part),
            Reading::Failed(_) => return,
            Reading::Done => {}
        }
        let primary = self.draft.keys.iter().position(|key| key.primary);
        match primary {
            Some(at) if part == Part::Key => {
                self.select(Node::Item(part, at), window, cx);
                self.focus(window, cx);
            }
            _ => self.add_node(part, window, cx),
        }
    }

    /// Whether the table could not be read.
    pub fn is_unread(&self) -> bool {
        matches!(self.reading, Reading::Failed(_))
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Whether closing the window would lose something.
    pub fn has_changes(&self) -> bool {
        self.draft != self.opened
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// What the table is called.
    pub fn name(&self) -> SharedString {
        if self.draft.name.is_empty() {
            "New table".into()
        } else {
            self.draft.name.clone().into()
        }
    }

    /// The keyboard goes to the first field that can be typed in, or to the tree without one.
    fn focus(&self, window: &mut Window, cx: &mut App) {
        if !matches!(self.reading, Reading::Done) {
            return self.focus_handle.focus(window, cx);
        }
        let mut inputs = self.form.inputs.iter();
        match inputs.find(|(_, _, input)| !input.read(cx).disabled) {
            Some((_, _, input)) => input.read(cx).focus_handle(cx).focus(window, cx),
            None => self.tree_focus.focus(window, cx),
        }
    }

    /// Shows the form of `node`. The keyboard goes to the tree: the input that may have
    /// had it is gone with its form.
    fn select(&mut self, node: Node, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = node;
        self.open_form(window, cx);
        self.tree_focus.focus(window, cx);
        cx.notify();
    }

    /// The design is another, so the last refusal no longer applies.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    /// Enter in a field. It walks a column's name and type and then the next column,
    /// which is added after the last one, so that a table is typed without the mouse.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = match self.selected {
            Node::Table if self.draft.columns.is_empty() => {
                return self.add_node(Part::Column, window, cx);
            }
            Node::Table => 0,
            Node::Item(Part::Column, at) => {
                let Some(column) = self.draft.columns.get(at) else {
                    return;
                };
                if column.name.trim().is_empty() {
                    return self.focus_slot(Slot::Name, window, cx);
                }
                let typed = self
                    .input(Slot::Type)
                    .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
                if column.data_type.trim().is_empty() && !typed {
                    return self.focus_slot(Slot::Type, window, cx);
                }
                at + 1
            }
            _ => return,
        };
        if at == self.draft.columns.len() {
            return self.add_node(Part::Column, window, cx);
        }
        self.select(Node::Item(Part::Column, at), window, cx);
        self.focus(window, cx);
    }

    /// The script to send; `None` while there is nothing to run or something is missing.
    fn runnable(&self) -> Option<Result<ScriptConfirmation, CoreError>> {
        if self.running || !matches!(self.reading, Reading::Done) {
            return None;
        }
        if !self.draft.problems().is_empty() {
            return None;
        }
        let script = self.draft.script(self.engine);
        let empty = script
            .as_ref()
            .is_ok_and(|confirmation| confirmation.script().is_empty());
        (!empty).then_some(script)
    }

    fn open_in_console(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(confirmation)) = self.runnable() else {
            return;
        };
        cx.emit(ScriptRequested(Script {
            title: Some(format!("{}.sql", self.draft.name).into()),
            text: confirmation.script().to_owned(),
        }));
    }

    /// Runs the script shown, asking first on production, and anywhere about a change
    /// that can lose data or changes what identifies a row.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let script = match self.runnable() {
            Some(Ok(confirmation)) => confirmation.script().to_owned(),
            Some(Err(refusal)) => {
                self.error = Some(refusal.to_string().into());
                return cx.notify();
            }
            None => return,
        };
        let source = self.backend.source_name();
        let question = if production::is_production(&source, cx) {
            Question::production(&source, script)
        } else if self
            .draft
            .changes(self.engine)
            .iter()
            .any(TableChange::is_risky)
        {
            Question::anywhere(&source, script)
        } else {
            return self.send(window, cx);
        };
        let designer = cx.entity();
        let run = move |window: &mut Window, cx: &mut App| {
            designer.update(cx, |designer, cx| designer.send(window, cx));
        };
        production::ask(question, run, window, cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(confirmation)) = self.runnable() else {
            return;
        };
        let answer = self.backend.run_script(confirmation);
        self.set_running(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.set_running(false, cx);
                match answer {
                    Ok(()) => {
                        this.opened = this.draft.clone();
                        cx.emit(TableApplied(this.draft.schema.clone()));
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Nothing can be edited while the script runs: a success closes the window.
    fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.running = running;
        self.error = None;
        self.lock_inputs(cx);
        cx.notify();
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

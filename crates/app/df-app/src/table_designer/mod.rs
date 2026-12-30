//! The table designer, a tab: the table as a tree on the left, the form of the selected
//! node on the right, and the script that creates it below. It runs the script and stays
//! as it is when the server refuses it.

mod catalog;
mod form;
mod panes;
mod suggest;
#[cfg(test)]
mod tests;
mod tree;
mod view;

use df_core::{Part, TableDraft};
use df_driver_api::Engine;
use gpui_kit::component::dock::PanelEvent;
use gpui_kit::*;

use crate::backend::Backend;
use catalog::Catalog;
use form::{Form, Slot};

/// What the tab asks of the editor area.
pub enum DesignerEvent {
    CloseRequested,
    /// The table is on the server, in this schema.
    Created(String),
}

/// A node of the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Table,
    Folder(Part),
    Item(Part, usize),
}

pub struct TableDesigner {
    backend: Backend,
    engine: Engine,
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
    /// Its tab is the one its group shows.
    shown: bool,
}

impl EventEmitter<PanelEvent> for TableDesigner {}

impl EventEmitter<DesignerEvent> for TableDesigner {}

impl TableDesigner {
    /// A new table in `schema`, on the source of `backend`.
    pub fn new(
        backend: Backend,
        schema: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = TableDraft::new(schema);
        let mut designer = Self {
            engine: backend.engine(),
            backend,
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
            shown: false,
        };
        designer.load_catalog(window, cx);
        designer.open_form(window, cx);
        designer
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Whether closing the tab would lose something.
    pub fn has_changes(&self) -> bool {
        self.draft != self.opened
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// What the tab is called.
    pub fn name(&self) -> SharedString {
        if self.draft.name.is_empty() {
            "New table".into()
        } else {
            self.draft.name.clone().into()
        }
    }

    /// The keyboard goes to the form, where the last key was typed.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.form.inputs.first() {
            Some((_, input)) => input.read(cx).focus_handle(cx).focus(window, cx),
            None => self.tree_focus.focus(window, cx),
        }
    }

    fn select(&mut self, node: Node, window: &mut Window, cx: &mut Context<Self>) {
        // The same position may hold another part after a removal or a move.
        let in_tree = self.tree_focus.contains_focused(window, cx);
        self.selected = node;
        self.open_form(window, cx);
        // The input that had the keyboard is gone with its form.
        if !in_tree {
            self.tree_focus.focus(window, cx);
        }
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

    /// Sends the script shown; the button is disabled while there is a problem.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running || !self.draft.problems().is_empty() {
            return;
        }
        let confirmation = match self.draft.script(self.engine) {
            Ok(confirmation) => confirmation,
            Err(refusal) => {
                self.error = Some(refusal.to_string().into());
                return cx.notify();
            }
        };
        let answer = self.backend.run_script(confirmation);
        self.set_running(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // Fails only once the tab is gone.
            let _ = this.update(cx, |this, cx| {
                this.set_running(false, cx);
                match answer {
                    Ok(()) => {
                        this.opened = this.draft.clone();
                        cx.emit(DesignerEvent::Created(this.draft.schema.clone()));
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Nothing can be edited while the script runs: a success closes the tab.
    fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.running = running;
        self.error = None;
        for (_, input) in &self.form.inputs {
            input.update(cx, |input, cx| {
                input.disabled = running;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Cancel asks the server to stop a running script, and otherwise closes the tab.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.backend.stop_action();
        } else {
            cx.emit(DesignerEvent::CloseRequested);
        }
    }
}

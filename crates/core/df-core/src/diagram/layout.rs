//! Where the user put things. Nothing of it is saved, so closing a diagram with a changed
//! layout asks first.

use super::{Diagram, DiscardAnswer, DiscardPrompt, Loss};

/// A cell of the grid the nodes are placed on; how large a cell is belongs to the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    pub column: usize,
    pub row: usize,
}

/// A short text on the diagram, tied to no table.
#[derive(Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub position: Position,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DiagramCloseOutcome {
    Closed,
    /// Nothing was closed: the user has to answer first.
    NeedsAnswer(DiscardPrompt),
    /// The user chose Cancel; the diagram stays open.
    StayedOpen,
}

impl Diagram {
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Where each node is, and then each note.
    pub fn cells(&self) -> Vec<Position> {
        let nodes = self.nodes.iter().map(|node| node.position);
        let notes = self.notes.iter().map(|note| note.position);
        nodes.chain(notes).collect()
    }

    /// `false` when the diagram has no such node.
    pub fn move_node(&mut self, table: &str, to: Position) -> bool {
        let node = self.nodes.iter_mut().find(|node| node.table == table);
        node.map(|node| node.position = to).is_some()
    }

    pub fn add_note(&mut self, text: impl Into<String>, position: Position) {
        self.notes.push(Note {
            text: text.into(),
            position,
        });
    }

    /// `index` is the note's in [`Self::notes`]; without such a note nothing changes, as in
    /// the two below.
    pub fn edit_note(&mut self, index: usize, text: impl Into<String>) {
        if let Some(note) = self.notes.get_mut(index) {
            note.text = text.into();
        }
    }

    pub fn move_note(&mut self, index: usize, to: Position) {
        if let Some(note) = self.notes.get_mut(index) {
            note.position = to;
        }
    }

    pub fn remove_note(&mut self, index: usize) {
        if index < self.notes.len() {
            self.notes.remove(index);
        }
    }

    /// Closes the diagram. With a changed layout and no `answer` nothing happens and the
    /// prompt to show is returned. The caller drops the diagram once it is `Closed`.
    pub fn close(&mut self, answer: Option<DiscardAnswer>) -> DiagramCloseOutcome {
        let lost = self.unsaved();
        if lost.is_empty() {
            return DiagramCloseOutcome::Closed;
        }
        match answer {
            None => DiagramCloseOutcome::NeedsAnswer(DiscardPrompt {
                question: "Discard unsaved layout changes?",
                lost,
            }),
            Some(DiscardAnswer::Cancel) => DiagramCloseOutcome::StayedOpen,
            Some(DiscardAnswer::Discard) => {
                for node in &mut self.nodes {
                    node.position = node.opened_at;
                }
                self.notes.clear();
                DiagramCloseOutcome::Closed
            }
        }
    }

    fn unsaved(&self) -> Vec<Loss> {
        let moved = self
            .nodes
            .iter()
            .filter(|node| node.position != node.opened_at)
            .map(|node| Loss::MovedNode(node.table.clone()));
        let notes = self.notes.iter().map(|note| Loss::Note(note.text.clone()));
        moved.chain(notes).collect()
    }
}

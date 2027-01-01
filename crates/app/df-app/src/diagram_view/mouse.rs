//! Moving the cards, the notes and the canvas with the mouse, and its wheel.

use df_core::{Diagram, Position};
use gpui_kit::*;

use super::DiagramPanel;

/// What a line of the wheel moves.
const LINE: Pixels = px(20.);
/// How far the wheel turns to make the diagram about 2.7 times as large.
const WHEEL: Pixels = px(300.);

/// What the pressed mouse moves.
#[derive(Clone, Copy)]
pub(super) enum Drag {
    /// Or a note.
    Card {
        /// As in the layout.
        index: usize,
        /// The pointer, from the corner of the card.
        grab: Point<Pixels>,
        /// The corner of the card, in the diagram.
        at: Point<Pixels>,
    },
    Canvas {
        /// The pointer, in the window.
        last: Point<Pixels>,
    },
}

impl DiagramPanel {
    /// The point of the diagram at a point of the window.
    pub(super) fn pointed(&self, at: Point<Pixels>) -> Point<Pixels> {
        self.camera.in_diagram(at - self.canvas.origin)
    }

    pub(super) fn pan(&mut self, by: Point<Pixels>) {
        if let Some(content) = self.layout().and_then(|layout| layout.bounds()) {
            self.camera.pan(by, content, self.canvas.size);
        }
    }

    pub(super) fn grab_card(&mut self, index: usize, pointer: Point<Pixels>) {
        let Some(card) = self
            .layout()
            .and_then(|layout| layout.cards().get(index).copied())
        else {
            return;
        };
        self.drag = Some(Drag::Card {
            index,
            grab: self.pointed(pointer) - card.origin,
            at: card.origin,
        });
    }

    pub(super) fn grab_canvas(&mut self, pointer: Point<Pixels>) {
        self.drag = Some(Drag::Canvas { last: pointer });
    }

    pub(super) fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.drag.is_some() && !event.dragging() {
            // The button was released outside the window.
            return self.release(cx);
        }
        let pointed = self.pointed(event.position);
        match &mut self.drag {
            None => return,
            Some(Drag::Card { grab, at, .. }) => *at = pointed - *grab,
            Some(Drag::Canvas { last }) => {
                let by = event.position - *last;
                *last = event.position;
                self.pan(by);
            }
        }
        cx.notify();
    }

    pub(super) fn release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let cell = match drag {
            Drag::Card { index, at, .. } => self.layout().map(|it| (index, it.cell_at(at))),
            Drag::Canvas { .. } => None,
        };
        if let (Some((index, cell)), Some(diagram)) = (cell, self.diagram_mut()) {
            move_card(diagram, index, cell);
        }
        cx.notify();
    }

    /// The wheel moves over the diagram and, with Ctrl, changes its size.
    pub(super) fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let mut delta = event.delta.pixel_delta(LINE);
        if event.modifiers.secondary(cx) {
            let zoom = self.camera.zoom() * (delta.y / WHEEL).exp();
            self.camera
                .zoom_to(zoom, event.position - self.canvas.origin);
        } else {
            if event.modifiers.shift && delta.x == Pixels::ZERO {
                delta = point(delta.y, Pixels::ZERO);
            }
            self.pan(delta);
        }
        cx.notify();
    }
}

/// Where each card is, and then each note.
pub(super) fn cells(diagram: &Diagram) -> Vec<Position> {
    let nodes = diagram.nodes().iter().map(|node| node.position);
    let notes = diagram.notes().iter().map(|note| note.position);
    nodes.chain(notes).collect()
}

/// Moves a card or a note to a cell; the one that was there takes its place.
pub(super) fn move_card(diagram: &mut Diagram, index: usize, to: Position) {
    let cells = cells(diagram);
    let Some(from) = cells.get(index) else {
        return;
    };
    if let Some(other) = cells.iter().position(|cell| *cell == to) {
        put(diagram, other, *from);
    }
    put(diagram, index, to);
}

fn put(diagram: &mut Diagram, index: usize, to: Position) {
    match diagram.nodes().get(index) {
        Some(node) => {
            let table = node.table.clone();
            diagram.move_node(&table, to);
        }
        None => diagram.move_note(index - diagram.nodes().len(), to),
    }
}

//! Moving the cards and the canvas with the mouse, and its wheel.

use df_core::{Diagram, Position};
use gpui_kit::*;

use super::geometry::Layout;
use super::{DiagramPanel, Reading};

/// What a line of the wheel moves.
const LINE: Pixels = px(20.);
/// How far the wheel turns to make the diagram about 2.7 times as large.
const WHEEL: Pixels = px(300.);

/// What the pressed mouse moves.
#[derive(Clone, Copy)]
pub(super) enum Drag {
    Card {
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
    fn pointed(&self, at: Point<Pixels>) -> Point<Pixels> {
        self.camera.in_diagram(at - self.canvas.origin)
    }

    fn pan(&mut self, by: Point<Pixels>) {
        let content = self.diagram().map(Layout::of);
        if let Some(content) = content.and_then(|layout| layout.bounds()) {
            self.camera.pan(by, content, self.canvas.size);
        }
    }

    pub(super) fn grab_card(&mut self, index: usize, pointer: Point<Pixels>) {
        let layout = self.diagram().map(Layout::of);
        let Some(card) = layout.and_then(|layout| layout.cards().get(index).copied()) else {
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
        if let (Drag::Card { index, at, .. }, Reading::Done(diagram)) = (drag, &mut self.reading) {
            let cell = Layout::of(diagram).cell_at(at);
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

/// Moves a card to a cell; the one that was there takes its place.
pub(super) fn move_card(diagram: &mut Diagram, index: usize, to: Position) {
    let Some(node) = diagram.nodes().get(index) else {
        return;
    };
    let (table, from) = (node.table.clone(), node.position);
    let mut others = diagram.nodes().iter().filter(|other| other.table != table);
    let there = others.find(|other| other.position == to);
    if let Some(other) = there.map(|other| other.table.clone()) {
        diagram.move_node(&other, from);
    }
    diagram.move_node(&table, to);
}

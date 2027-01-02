//! The line of each foreign key, around the cards. No card is ever between two columns of the
//! grid, nor between two of its rows: that is where a line turns.

use std::collections::HashMap;

use df_core::diagram::Diagram;
use gpui_kit::*;

use super::geometry::{GAP_ACROSS, GAP_DOWN, HEADER, Layout, column_middle};

const LABEL: Size<Pixels> = size(px(144.), px(14.));
/// Between a card and the name of a line that leaves it.
const LABEL_GAP: Pixels = px(6.);
/// The last stretch of a line, at least, with room for its arrow.
const STUB: Pixels = px(12.);
/// Lines turn this far from each other, and share the place again after so many.
const LANE: Pixels = px(6.);
const LANES: usize = 9;

/// A line that leaves a card and enters another by their sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// The place of its foreign key among the edges.
    pub edge: usize,
    /// Its ends and where it turns; some are the same point when it turns less.
    pub points: [Point<Pixels>; 6],
    /// Where its name goes, over its start; `None` when it starts at no column.
    pub label: Option<Bounds<Pixels>>,
}

impl Line {
    pub fn from(&self) -> Point<Pixels> {
        self.points[0]
    }

    pub fn to(&self) -> Point<Pixels> {
        self.points[5]
    }

    /// What holds the line.
    pub fn bounds(&self) -> Bounds<Pixels> {
        let corners = self.points.iter().map(|at| Bounds::from_corners(*at, *at));
        let start = Bounds::from_corners(self.from(), self.from());
        corners.fold(start, |all, at| all.union(&at))
    }
}

/// A card, and where a line touches it: at a column, or at the title without one.
struct End {
    card: Bounds<Pixels>,
    column: Option<Pixels>,
}

impl End {
    fn height(&self) -> Pixels {
        self.card.top() + self.column.unwrap_or(HEADER / 2.)
    }
}

impl Layout {
    /// Each goes from the row of the foreign key's first column to the one it points to.
    pub fn lines(&self, diagram: &Diagram) -> Vec<Line> {
        let nodes = diagram.nodes().iter().zip(self.cards());
        let nodes: HashMap<&str, _> = nodes.map(|it| (it.0.table.as_str(), it)).collect();
        let end = |table: &str, column: Option<&String>| {
            let (node, card) = nodes.get(table)?;
            Some(End {
                card: **card,
                column: column_middle(node, column, self.shown()),
            })
        };
        let edges = diagram.edges().iter().enumerate();
        let lines = edges.filter_map(|(index, edge)| {
            let from = end(&edge.table, edge.columns.first())?;
            let to = end(&edge.referenced_table, edge.referenced_columns.first())?;
            Some(self.line(index, &from, &to))
        });
        lines.collect()
    }

    /// Between cards one over the other, or from a card to itself, the line goes around by the
    /// right.
    fn line(&self, edge: usize, from: &End, to: &End) -> Line {
        let (from_y, to_y) = (from.height(), to.height());
        let by_right = to.card.right() >= from.card.left();
        let into_left = to.card.left() >= from.card.right();
        let start = if by_right {
            from.card.right()
        } else {
            from.card.left()
        };
        let end = if into_left {
            to.card.left()
        } else {
            to.card.right()
        };
        let lane = LANE * (edge % LANES) as f32;
        // Past the name of the line: where one that enters the next card turns too.
        let past = GAP_ACROSS - STUB - lane;
        let leave = start + if by_right { past } else { -past };
        let enter = match (by_right, into_left) {
            (_, true) => end - STUB - lane,
            (true, false) => end + past,
            (false, false) => end + STUB + lane,
        };
        let (out, across, into) = if self.is_clear(from_y, start, enter) {
            (enter, from_y, enter)
        } else if self.is_clear(to_y, leave, end) {
            (leave, from_y, leave)
        } else {
            let mut cell = self.cell_at(from.card.origin);
            cell.row += usize::from(to_y >= from_y);
            let between = self.origin_of(cell).y - GAP_DOWN + STUB / 2. + lane / 2.;
            (leave, between, enter)
        };
        let left = if by_right {
            start + LABEL_GAP
        } else {
            start - LABEL_GAP - LABEL.width
        };
        let over = point(left, from_y - LABEL.height);
        Line {
            edge,
            points: [
                point(start, from_y),
                point(out, from_y),
                point(out, across),
                point(into, across),
                point(into, to_y),
                point(end, to_y),
            ],
            label: from.column.map(|_| Bounds::new(over, LABEL)),
        }
    }

    /// Whether no card is at this height between two places.
    fn is_clear(&self, height: Pixels, one: Pixels, other: Pixels) -> bool {
        let (left, right) = (one.min(other), one.max(other));
        !self.cards().iter().any(|card| {
            let across = card.left() < right && card.right() > left;
            across && card.top() <= height && height <= card.bottom()
        })
    }
}

//! Where the cards and the lines go, in the pixels of the diagram at its real size.

use df_core::diagram::{Diagram, Edge, Node, Position};
use df_driver_api::ColumnInfo;
use gpui_kit::*;

pub const CARD_WIDTH: Pixels = px(260.);
pub const HEADER: Pixels = px(28.);
/// The height of a column of a table.
pub const ROW: Pixels = px(20.);
/// Above and below the columns of a section.
const PADDING: Pixels = px(4.);
/// Between two columns of cards, where the names of the lines go.
const GAP_ACROSS: Pixels = px(160.);
const GAP_DOWN: Pixels = px(48.);
/// The height of a row of the grid without cards.
const EMPTY_ROW: Pixels = px(120.);
const LABEL: Size<Pixels> = size(px(144.), px(14.));
/// Between a card and the name of a line that leaves it.
const LABEL_GAP: Pixels = px(6.);
/// How far a line reaches out of its cards, at least, and when it goes around by the right.
const BEND: Pixels = px(60.);
const BEND_AROUND: Pixels = px(150.);

/// A column in its card.
pub struct Row<'a> {
    pub column: &'a ColumnInfo,
    pub is_key: bool,
    /// From the top of the card.
    pub top: Pixels,
}

/// What a card holds under its title: the columns of the primary key, and then the rest.
pub struct Contents<'a> {
    pub rows: Vec<Row<'a>>,
    /// Where the rest starts, when there are both.
    pub divider: Option<Pixels>,
    height: Pixels,
}

pub fn contents(node: &Node) -> Contents<'_> {
    let is_key = |column: &&ColumnInfo| node.primary_key.contains(&column.name);
    let (keys, rest): (Vec<_>, Vec<_>) = node.columns.iter().partition(is_key);
    let divided = !keys.is_empty() && !rest.is_empty();
    let mut rows = Vec::with_capacity(node.columns.len());
    let mut divider = None;
    let mut top = HEADER;
    for (columns, is_key) in [(keys, true), (rest, false)] {
        if columns.is_empty() {
            continue;
        }
        if divided && !is_key {
            divider = Some(top);
        }
        top += PADDING;
        for column in columns {
            rows.push(Row {
                column,
                is_key,
                top,
            });
            top += ROW;
        }
        top += PADDING;
    }
    Contents {
        rows,
        divider,
        height: top,
    }
}

/// The middle of the column's row, from the top of its card.
fn column_middle(node: &Node, name: Option<&String>) -> Pixels {
    let rows = contents(node).rows;
    let row = rows.iter().find(|row| Some(&row.column.name) == name);
    row.map_or(HEADER / 2., |row| row.top + ROW / 2.)
}

/// The place of every card. A row of the grid is as high as its highest card.
pub struct Layout {
    /// In the order of the nodes.
    cards: Vec<Bounds<Pixels>>,
    /// The top of each row with a card in it or under it, and of the next one.
    tops: Vec<Pixels>,
}

impl Layout {
    pub fn of(diagram: &Diagram) -> Self {
        let nodes = diagram.nodes();
        let rows = nodes.iter().map(|node| node.position.row + 1).max();
        let mut heights = vec![Pixels::ZERO; rows.unwrap_or(0)];
        for node in nodes {
            let height = &mut heights[node.position.row];
            *height = (*height).max(contents(node).height);
        }
        let mut tops = vec![Pixels::ZERO];
        let mut top = Pixels::ZERO;
        for height in heights {
            let height = if height == Pixels::ZERO {
                EMPTY_ROW
            } else {
                height
            };
            top += height + GAP_DOWN;
            tops.push(top);
        }
        let mut layout = Self {
            cards: Vec::new(),
            tops,
        };
        let cards = nodes.iter().map(|node| {
            let size = size(CARD_WIDTH, contents(node).height);
            Bounds::new(layout.origin_of(node.position), size)
        });
        layout.cards = cards.collect();
        layout
    }

    pub fn cards(&self) -> &[Bounds<Pixels>] {
        &self.cards
    }

    /// Puts a card anywhere, as while it is dragged.
    pub fn place(&mut self, index: usize, origin: Point<Pixels>) {
        if let Some(card) = self.cards.get_mut(index) {
            card.origin = origin;
        }
    }

    /// The top left corner of a cell of the grid.
    pub fn origin_of(&self, cell: Position) -> Point<Pixels> {
        let last = self.tops.len() - 1;
        let top = self.tops[cell.row.min(last)];
        let under = cell.row.saturating_sub(last) as f32;
        point(
            (CARD_WIDTH + GAP_ACROSS) * cell.column as f32,
            top + (EMPTY_ROW + GAP_DOWN) * under,
        )
    }

    /// The cell a card whose corner is at `origin` is nearest to.
    pub fn cell_at(&self, origin: Point<Pixels>) -> Position {
        let column = (origin.x / (CARD_WIDTH + GAP_ACROSS)).round().max(0.) as usize;
        let away = |row| (self.origin_of(Position { column, row }).y - origin.y).abs();
        let mut row = 0;
        while away(row + 1) < away(row) {
            row += 1;
        }
        Position { column, row }
    }

    /// What holds every card; `None` without any.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.cards
            .iter()
            .copied()
            .reduce(|all, card| all.union(&card))
    }

    /// The line of a foreign key, from the row of its first column to the one it points to.
    /// `None` when the diagram lacks either table, which its edges rule out.
    pub fn line(&self, diagram: &Diagram, edge: &Edge) -> Option<Line> {
        let end = |table: &str, column: Option<&String>| {
            let at = diagram
                .nodes()
                .iter()
                .position(|node| node.table == table)?;
            let card = *self.cards.get(at)?;
            let y = card.top() + column_middle(&diagram.nodes()[at], column);
            Some((card, y))
        };
        let from = end(&edge.table, edge.columns.first())?;
        let to = end(&edge.referenced_table, edge.referenced_columns.first())?;
        Some(Line::between(from, to))
    }
}

/// A curve that leaves a card and enters another by their sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: Point<Pixels>,
    /// The curve's control points.
    pub controls: [Point<Pixels>; 2],
    pub to: Point<Pixels>,
    /// Where its name goes, over its start.
    pub label: Bounds<Pixels>,
}

impl Line {
    /// Each end is a card and the height of the line there. Between cards one over the
    /// other, or from a card to itself, the line goes around by the right.
    fn between(from: (Bounds<Pixels>, Pixels), to: (Bounds<Pixels>, Pixels)) -> Self {
        let ((from, from_y), (to, to_y)) = (from, to);
        let by_right = to.right() >= from.left();
        let into_left = to.left() >= from.right();
        let start = point(if by_right { from.right() } else { from.left() }, from_y);
        let end = point(if into_left { to.left() } else { to.right() }, to_y);
        let bend = if by_right && !into_left {
            // Past the name of the line.
            BEND_AROUND
        } else {
            ((end.x - start.x).abs() / 2.).max(BEND)
        };
        let aside = |right: bool| if right { bend } else { -bend };
        let left = if by_right {
            start.x + LABEL_GAP
        } else {
            start.x - LABEL_GAP - LABEL.width
        };
        Self {
            from: start,
            controls: [
                point(start.x + aside(by_right), start.y),
                point(end.x + aside(!into_left), end.y),
            ],
            to: end,
            label: Bounds::new(point(left, start.y - LABEL.height), LABEL),
        }
    }

    /// What holds the curve.
    pub fn bounds(&self) -> Bounds<Pixels> {
        let [out, into] = self.controls;
        let points = [out, into, self.to];
        let corner = |at: Point<Pixels>| Bounds::from_corners(at, at);
        points.into_iter().fold(corner(self.from), |all, at| {
            Bounds::from_corners(all.origin.min(&at), all.bottom_right().max(&at))
        })
    }
}

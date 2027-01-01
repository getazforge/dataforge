//! The automatic layout: the tables in bands, one beside the other. Those nothing references
//! go first, and each of the others in the band after the nearest one it is joined to, so that
//! a foreign key never leaves its band or the next one.

use std::collections::{HashMap, HashSet};
use std::mem;

use super::{Diagram, Position};

/// How many times the bands are put in order; more hardly untangle anything else.
const SWEEPS: usize = 8;

impl Diagram {
    /// Places every node and note again. What has no foreign key goes at the end.
    pub fn arrange(&mut self) {
        let joined = self.joined();
        let mut bands = self.bands(&joined);
        untangle(&mut bands, &joined);

        let nodes = self.nodes.len();
        let count = nodes + self.notes.len();
        let side = count.isqrt().max(1);
        // A longer band takes several columns.
        let bands = bands.iter().flat_map(|band| band.chunks(2 * side));
        let mut columns: Vec<&[usize]> = bands.collect();
        let highest = |columns: &[&[usize]]| columns.iter().map(|it| it.len()).max().unwrap_or(0);
        let alone = (0..count).filter(|at| joined.get(*at).is_none_or(Vec::is_empty));
        let alone: Vec<usize> = alone.collect();
        columns.extend(alone.chunks(highest(&columns).max(side)));

        let rows = highest(&columns);
        for (column, cards) in columns.into_iter().enumerate() {
            let top = (rows - cards.len()) / 2;
            for (row, &card) in cards.iter().enumerate() {
                let row = top + row;
                let position = Position { column, row };
                match self.nodes.get_mut(card) {
                    Some(node) => node.position = position,
                    None => self.notes[card - nodes].position = position,
                }
            }
        }
    }

    /// Takes the schema as it was just `read`. The nodes still there and the notes stay where
    /// they are; the new nodes go where the automatic layout has them, or near.
    pub fn refresh(&mut self, mut read: Self) {
        read.arrange();
        let old = self.nodes.iter().map(|node| (node.table.as_str(), node));
        let old: HashMap<&str, _> = old.collect();
        let mut taken: HashSet<Position> = self.notes.iter().map(|note| note.position).collect();
        let mut new = Vec::new();
        for node in &mut read.nodes {
            match old.get(node.table.as_str()) {
                Some(old) => {
                    (node.position, node.opened_at) = (old.position, old.opened_at);
                    taken.insert(node.position);
                }
                None => new.push(node),
            }
        }
        for node in new {
            node.position = free_cell(&taken, node.position);
            node.opened_at = node.position;
            taken.insert(node.position);
        }
        (self.nodes, self.edges) = (read.nodes, read.edges);
    }

    /// The nearest cell with nothing in it, along the row or the column of `near`.
    pub fn free_cell(&self, near: Position) -> Position {
        free_cell(&self.cells().into_iter().collect(), near)
    }

    /// The other tables each node has a foreign key to or from, by their place in the nodes.
    fn joined(&self) -> Vec<Vec<usize>> {
        let mut joined = vec![Vec::new(); self.nodes.len()];
        for (from, to) in self.references() {
            joined[from].push(to);
            joined[to].push(from);
        }
        joined
    }

    /// Each foreign key between two tables, by their place in the nodes.
    fn references(&self) -> impl Iterator<Item = (usize, usize)> {
        let nodes = self.nodes.iter().enumerate();
        let places: HashMap<&str, usize> = nodes.map(|(at, it)| (it.table.as_str(), at)).collect();
        let edges = self.edges.iter().filter_map(move |edge| {
            let place = |table: &str| places.get(table).copied();
            Some((place(&edge.table)?, place(&edge.referenced_table)?))
        });
        edges.filter(|(from, to)| from != to)
    }

    fn bands(&self, joined: &[Vec<usize>]) -> Vec<Vec<usize>> {
        let referenced: HashSet<usize> = self.references().map(|(_, to)| to).collect();
        let tables = (0..joined.len()).filter(|at| !joined[*at].is_empty());
        let (others, first): (Vec<_>, Vec<_>) = tables.partition(|at| referenced.contains(at));
        // Where all are referenced, in a circle, any of them starts.
        let starts = [first]
            .into_iter()
            .chain(others.into_iter().map(|at| vec![at]));
        let mut placed = vec![false; joined.len()];
        let mut take = |at: &usize| !mem::replace(&mut placed[*at], true);
        let mut bands: Vec<Vec<usize>> = Vec::new();
        for start in starts {
            let mut next: Vec<usize> = start.into_iter().filter(&mut take).collect();
            let mut depth = 0;
            while !next.is_empty() {
                let reached = next.iter().flat_map(|at| &joined[*at]).copied();
                let reached = reached.filter(&mut take).collect();
                if depth == bands.len() {
                    bands.push(Vec::new());
                }
                bands[depth].append(&mut next);
                next = reached;
                depth += 1;
            }
        }
        bands
    }
}

/// Orders each band by where the tables its own are joined to are, so that few lines cross.
fn untangle(bands: &mut [Vec<usize>], joined: &[Vec<usize>]) {
    // From the middle of its band.
    let mut heights = vec![0.; joined.len()];
    let settle = |band: &[usize], heights: &mut [f32]| {
        for (row, &table) in band.iter().enumerate() {
            heights[table] = row as f32 - (band.len() - 1) as f32 / 2.;
        }
    };
    for band in bands.iter() {
        settle(band, &mut heights);
    }
    for sweep in 0..SWEEPS {
        for step in 0..bands.len() {
            let forwards = sweep % 2 == 0;
            let at = if forwards {
                step
            } else {
                bands.len() - 1 - step
            };
            let band = &mut bands[at];
            band.sort_by_cached_key(|&table| {
                let others = &joined[table];
                let sum: f32 = others.iter().map(|other| heights[*other]).sum();
                // In thousandths: a float has no order of its own.
                (sum / others.len() as f32 * 1000.) as i64
            });
            settle(band, &mut heights);
        }
    }
}

fn free_cell(taken: &HashSet<Position>, near: Position) -> Position {
    let Position { column, row } = near;
    let around = (0..=taken.len()).flat_map(|away| {
        let left = column.checked_sub(away);
        let above = row.checked_sub(away);
        [
            left.map(|column| Position { column, row }),
            Some(Position {
                column: column + away,
                row,
            }),
            above.map(|row| Position { column, row }),
            Some(Position {
                column,
                row: row + away,
            }),
        ]
    });
    let mut free = around.flatten().filter(|cell| !taken.contains(cell));
    // There are more cells than what is in them.
    free.next().unwrap_or(near)
}

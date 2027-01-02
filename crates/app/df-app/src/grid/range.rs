//! The cells selected together. The table selects one cell, row or column; here is the
//! rectangle from the cell a selection began at to the table's selected cell.

use std::ops::Range;

use df_core::grid::{Staged, Value, aggregate};
use df_driver_api::{Column, Row};
use gpui_kit::base::actions::{SelectDown, SelectNextColumn, SelectPrevColumn, SelectUp};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::table::{TableDelegate, TableSelection, TableState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::GridPanel;
use super::column::Holds;
use super::delegate::{GridDelegate, Source};
use super::editor::Surface;
use super::views::View;
use crate::backend::Place;

actions!(grid, [ExtendUp, ExtendDown, ExtendLeft, ExtendRight]);

/// A cell by its row and the position its column is shown at.
type At = (usize, usize);

/// What the mouse and the arrows have selected beyond the table's own selection.
#[derive(Debug, Default)]
pub(super) struct Extent {
    /// Where the selection began and the cell it reaches. It holds only while the
    /// table's selected cell is the one it reaches, so any other move collapses it.
    ends: Option<(At, At)>,
    /// Where a drag would start from, while the left button is held.
    pressed: Option<At>,
}

/// Selected cells, by the grid's rows and the positions of the columns shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

impl Area {
    pub fn between(a: At, b: At) -> Self {
        Self {
            rows: a.0.min(b.0)..a.0.max(b.0) + 1,
            columns: a.1.min(b.1)..a.1.max(b.1) + 1,
        }
    }

    pub fn cells(&self) -> usize {
        self.rows.len() * self.columns.len()
    }

    pub fn holds(&self, (row, column): At) -> bool {
        self.rows.contains(&row) && self.columns.contains(&column)
    }
}

/// The selected cells in numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionSummary {
    pub cells: usize,
    /// Cells that are not NULL.
    pub count: usize,
    /// `None` when a cell is not a number.
    pub sum: Option<String>,
    /// Over the cells that are numbers.
    pub average: Option<String>,
    pub median: Option<String>,
    /// Of text or of dates when every selected column holds that, else of the numbers.
    pub min: Option<String>,
    pub max: Option<String>,
}

/// A `TIME` of MySQL also holds spans, which do not compare as they are written:
/// `-01:00:00`, `100:00:00`. No date or time of day looks like that.
fn is_span(value: &str) -> bool {
    value
        .find(':')
        .is_some_and(|colon| colon == 3 || value.starts_with('-'))
}

/// The last summary, and the rows, the columns and the state of their values it is of.
#[derive(Default)]
pub(super) struct Summary {
    of: Option<(Range<usize>, Vec<usize>, [u64; 3])>,
    value: Option<SelectionSummary>,
}

impl Summary {
    /// Adds the cells up again if they are others, or their values may have changed.
    pub fn follow(&mut self, table: &TableState<GridDelegate>, cx: &App) {
        let delegate = table.delegate();
        let versions = delegate.versions();
        let area = delegate.area(table.selection(), cx);
        let of = area.as_ref().and_then(|area| {
            let columns = delegate.sources(area.columns.clone())?.to_vec();
            Some((area.rows.clone(), columns, versions))
        });
        if self.of != of {
            self.value = area.and_then(|area| delegate.summarize(&area));
            self.of = of;
        }
    }
}

impl GridDelegate {
    /// What changes when the values held may have.
    pub(super) fn versions(&self) -> [u64; 3] {
        [self.generation, self.reads, self.pages_held]
    }

    /// The ends of the range that reaches the selected cell.
    fn ends(&self, selection: TableSelection) -> Option<(At, At)> {
        let TableSelection::Cell(row, column) = selection else {
            return None;
        };
        self.extent.ends.filter(|(_, head)| *head == (row, column))
    }

    /// The range of several cells, when that is what is selected.
    pub(super) fn range(&self, selection: TableSelection) -> Option<Area> {
        self.ends(selection)
            .map(|(anchor, head)| Area::between(anchor, head))
    }

    /// All that is selected.
    pub(super) fn area(&self, selection: TableSelection, cx: &App) -> Option<Area> {
        self.selected_area(selection, self.rows_count(cx), self.columns_count(cx))
    }

    /// [`Self::area`] in a grid of `rows` by `columns`.
    pub(super) fn selected_area(
        &self,
        selection: TableSelection,
        rows: usize,
        columns: usize,
    ) -> Option<Area> {
        let area = match selection {
            TableSelection::Cell(row, column) => self
                .range(selection)
                .unwrap_or_else(|| Area::between((row, column), (row, column))),
            TableSelection::Row(row) => Area {
                rows: row..row + 1,
                columns: 0..columns,
            },
            TableSelection::Column(column) => Area {
                rows: 0..rows,
                columns: column..column + 1,
            },
            TableSelection::None => return None,
        };
        // The table keeps its selection when fewer rows replace the ones it was made in.
        (area.rows.end <= rows && area.columns.end <= columns).then_some(area)
    }

    /// The cell's value as shown, NULL for one that only the server will know: a default or
    /// an expression. `None` while its page is not held.
    pub(super) fn value(&self, row: usize, column: usize) -> Option<&Value> {
        if let Place::New(new) = self.place(row) {
            return Some(self.new_value(new, column).map_or(&None, Staged::value));
        }
        match &self.source {
            Source::Empty => None,
            Source::Table(pages) => match pages.edit(row as u64, column) {
                Some(staged) => Some(staged.value()),
                None => pages.row(row as u64)?.get(column),
            },
            Source::Result(rows) => rows.get(row)?.get(column),
        }
    }

    /// `None` for a single cell, and unless every row is held: numbers of a part would
    /// pass for those of all.
    pub(super) fn summarize(&self, area: &Area) -> Option<SelectionSummary> {
        if area.cells() < 2 {
            return None;
        }
        let columns = self.sources(area.columns.clone())?;
        let mut values = Vec::with_capacity(area.cells());
        for row in area.rows.clone() {
            for &column in columns {
                values.push(self.value(row, column)?.as_deref());
            }
        }
        let total = aggregate(values.iter().copied());
        let mut summary = SelectionSummary {
            cells: area.cells(),
            count: total.count as usize,
            sum: total.sum,
            ..SelectionSummary::default()
        };
        let mut numbers = 0;
        if let Some(of) = total.numbers {
            numbers = of.count;
            (summary.average, summary.median) = (of.average, of.median);
            (summary.min, summary.max) = (Some(of.min), Some(of.max));
        }
        // Numbers in a text column are still compared as numbers.
        let filled = values.iter().flatten().filter(|value| !value.is_empty());
        if let Some(holds) = self.ordered_as_text(columns)
            && filled.clone().count() as u64 > numbers
            && !filled.clone().any(|value| is_span(value))
        {
            let shown = |value: &&str| self.look.line(value, holds).into_owned();
            summary.min = filled.clone().min().map(shown);
            summary.max = filled.max().map(shown);
        }
        Some(summary)
    }

    /// What all the columns hold, when that is text or dates: values that compare as they
    /// are written. An interval does not.
    fn ordered_as_text(&self, columns: &[usize]) -> Option<Holds> {
        let holds = |&column: &usize| {
            let type_name = &self.schema.get(column)?.type_name;
            let interval = type_name.to_lowercase().starts_with("interval");
            (!interval).then(|| Holds::of(type_name))
        };
        let first = holds(columns.first()?)?;
        let same = columns.iter().all(|column| holds(column) == Some(first));
        (same && matches!(first, Holds::Text | Holds::Time)).then_some(first)
    }

    /// The columns and rows of the area; `None` unless every row is held.
    pub(super) fn part(&self, area: &Area) -> Option<(Vec<Column>, Vec<Row>)> {
        let sources = self.sources(area.columns.clone())?;
        let columns = sources
            .iter()
            .map(|&column| self.schema.get(column).cloned());
        let rows = area.rows.clone().map(|row| {
            let values = sources
                .iter()
                .map(|&column| self.value(row, column).cloned());
            values.collect::<Option<Row>>()
        });
        Some((
            columns.collect::<Option<_>>()?,
            rows.collect::<Option<_>>()?,
        ))
    }
}

impl Extent {
    /// Forgets a range that the table's own selection has left.
    pub fn follow(&mut self, selection: TableSelection) {
        self.ends = self
            .ends
            .filter(|(_, (row, column))| selection == TableSelection::Cell(*row, *column));
    }
}

/// Selects from `anchor` to `head`.
fn extend(
    state: &mut TableState<GridDelegate>,
    anchor: At,
    head: At,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    state.delegate_mut().extent.ends = (anchor != head).then_some((anchor, head));
    state.set_selected_cell(head.0, head.1, cx);
}

/// Has the cell take part in a range: a click with Shift ends one there, and a drag
/// with the left button goes on with it.
pub(super) fn selectable(
    cell: Stateful<Div>,
    at: At,
    delegate: &GridDelegate,
    cx: &mut Context<TableState<GridDelegate>>,
) -> Stateful<Div> {
    // Its editor takes the mouse.
    let column = delegate.layout.source(at.1);
    if column.is_some_and(|column| delegate.editor_at(at.0, column, Surface::Cells).is_some()) {
        return cell;
    }
    // The table itself colours the cell a range reaches: it is the selected one.
    let ends = delegate.extent.ends.filter(|(_, head)| *head != at);
    let ranged = ends.is_some_and(|(anchor, head)| Area::between(anchor, head).holds(at));
    cell.when(ranged, |cell| cell.bg(cx.theme().table_active))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |state, event: &MouseDownEvent, _, cx| press(state, at, event, cx)),
        )
        .on_mouse_move(cx.listener(move |state, event: &MouseMoveEvent, _, cx| {
            let extent = &state.delegate().extent;
            let Some(anchor) = extent.pressed.filter(|_| event.dragging()) else {
                return;
            };
            if extent.ends.map_or(anchor, |(_, head)| head) != at {
                extend(state, anchor, at, cx);
            }
        }))
}

fn press(
    state: &mut TableState<GridDelegate>,
    at: At,
    event: &MouseDownEvent,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let selected = state.selected_cell();
    let extent = &mut state.delegate_mut().extent;
    if event.modifiers.shift {
        let anchor = extent.ends.map(|(anchor, _)| anchor);
        let anchor = anchor.or(selected).unwrap_or(at);
        extent.pressed = Some(anchor);
        extend(state, anchor, at, cx);
    } else {
        extent.pressed = Some(at);
        extent.ends = None;
        cx.notify();
    }
}

impl GridPanel {
    /// Ends a drag, and moves the range's end with Shift and the arrows.
    pub(super) fn on_ranges(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        grid.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
            // The table would take the end of a drag for a click on the row or cell there.
            if this.release(cx) {
                cx.stop_propagation();
            }
        }))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.release(cx);
            }),
        )
        .on_action(cx.listener(|this, _: &ExtendUp, window, cx| {
            this.extend_by((-1, 0), SelectUp, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ExtendDown, window, cx| {
            this.extend_by((1, 0), SelectDown, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ExtendLeft, window, cx| {
            this.extend_by((0, -1), SelectPrevColumn, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ExtendRight, window, cx| {
            this.extend_by((0, 1), SelectNextColumn, window, cx);
        }))
    }

    /// Whether the button that was held had dragged out a range.
    fn release(&self, cx: &mut Context<Self>) -> bool {
        self.table.update(cx, |state, _| {
            let extent = &mut state.delegate_mut().extent;
            extent.pressed.take().is_some() && extent.ends.is_some()
        })
    }

    /// Moves the range's end one cell with `step`, the table's own move there, which
    /// also scrolls to it.
    fn extend_by(
        &self,
        (down, right): (isize, isize),
        step: impl Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // On its side, the rows are across.
        let (down, right) = match (&self.view, self.surface(window)) {
            (View::Table, Surface::Cells) => (down, right),
            (View::Transposed(_), Surface::Cells) => (right, down),
            _ => return,
        };
        let stepped = self.table.update(cx, |state, cx| {
            let (row, column) = state.selected_cell()?;
            let head = (
                row.checked_add_signed(down)?,
                column.checked_add_signed(right)?,
            );
            let delegate = state.delegate_mut();
            let inside = head.0 < delegate.rows_count(cx) && head.1 < delegate.columns_count(cx);
            if !inside || delegate.editor.is_some() {
                return None;
            }
            let ends = &mut delegate.extent.ends;
            let anchor = ends.map_or((row, column), |(anchor, _)| anchor);
            *ends = (anchor != head).then_some((anchor, head));
            Some(())
        });
        if stepped.is_some() {
            window.dispatch_action(Box::new(step), cx);
        }
    }

    /// The selected cells in numbers; `None` unless they are several.
    pub fn selection_summary(&self) -> Option<&SelectionSummary> {
        self.summary.value.as_ref()
    }
}

//! How the open table's columns are laid out: which are shown, in what order, pinned and
//! how wide.
//!
//! The table component counts the columns it shows, and so do the selection and the
//! ranges: a `position`. Rows, pending edits and the core's columns count those of the
//! server: a `column`. Everything the component says goes through
//! [`ColumnLayout::source`] on its way in.

use std::ops::Range;

use df_core::workspace::{ColumnLayout, SavedColumn, TableKey};
use gpui_kit::component::table::{Column, TableEvent, TableSelection, TableState};
use gpui_kit::*;

use super::GridPanel;
use super::column::{MIN_WIDTH, needed_width};
use super::delegate::GridDelegate;
use super::range::Extent;
use super::switch::TableName;
use crate::project_store;

/// Rows on each side of the visible ones that a column fitted to its content is as wide
/// as.
const AROUND: usize = 200;
/// What the table leaves after its last column.
const END: f32 = 12.;

impl GridDelegate {
    /// The column shown at `position`, as the table draws it.
    pub(super) fn laid_column(&self, position: usize) -> Option<Column> {
        let source = self.layout.source(position)?;
        let laid = self.layout.column(source)?;
        let mut column = self.columns.get(source)?.clone();
        if let Some(width) = laid.width {
            column.width = px(width);
        }
        Some(if laid.pinned {
            column.fixed_left()
        } else {
            column
        })
    }

    /// The columns shown at `positions`; `None` when there are fewer.
    pub(super) fn sources(&self, positions: Range<usize>) -> Option<&[usize]> {
        self.layout.shown().get(positions)
    }

    /// One value per column of the server, as the columns are shown.
    pub(super) fn as_shown<T: Clone>(&self, values: &[T]) -> Vec<T> {
        let sources = self.layout.shown().iter();
        sources
            .filter_map(|&column| values.get(column).cloned())
            .collect()
    }

    /// The width that shows the column's name and its values around the visible rows.
    pub(super) fn content_width(&self, position: usize) -> Option<Pixels> {
        let column = self.layout.source(position)?;
        let first = (self.visible.start as usize).saturating_sub(AROUND);
        let rows = first..(self.visible.end as usize + AROUND).min(self.row_count());
        let longest = rows
            .map(|row| {
                let shown = self.cell(row, column);
                self.line(column, &shown).chars().count()
            })
            .max();
        let name = &self.schema.get(column)?.name;
        Some(needed_width(name, longest.unwrap_or_default(), &self.look))
    }

    fn table_key(&self) -> Option<TableKey> {
        let TableName { schema, table, .. } = self.table_name.clone()?;
        Some(TableKey {
            data_source: self.backend.source_name(),
            schema,
            table,
        })
    }

    /// How the open table's columns were left.
    pub(super) fn saved_columns(&self, cx: &App) -> Vec<SavedColumn> {
        let Some(table) = self.table_key() else {
            return Vec::new();
        };
        project_store::read(cx, |store, project| store.load_columns(project, &table))
    }

    fn save_columns(&self, cx: &mut App) {
        // A console's result has no table to remember them by.
        if let Some(table) = self.table_key() {
            let columns = self.layout.saved(&self.names());
            project_store::write(cx, |store, project| {
                store.save_columns(project, &table, columns)
            });
        }
    }

    /// The names of the server's columns.
    pub(super) fn names(&self) -> Vec<&str> {
        let columns = self.schema.iter();
        columns.map(|column| column.name.as_str()).collect()
    }
}

/// Changes how the columns are laid out and remembers it. What was selected stays so
/// wherever it is shown now; a range, whose cells may be apart, goes.
pub(super) fn lay_out(
    state: &mut TableState<GridDelegate>,
    change: impl FnOnce(&mut ColumnLayout),
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let selection = state.selection();
    let delegate = state.delegate_mut();
    let before = delegate.layout.clone();
    change(&mut delegate.layout);
    if delegate.layout == before {
        return;
    }
    delegate.save_columns(cx);
    if delegate.layout.shown() != before.shown() {
        delegate.extent = Extent::default();
        let now = |position| delegate.layout.position(before.source(position)?);
        let moved = match selection {
            TableSelection::Cell(row, position) => {
                now(position).map(|position| TableSelection::Cell(row, position))
            }
            TableSelection::Column(position) => now(position).map(TableSelection::Column),
            other => Some(other),
        };
        state.set_selection(moved.unwrap_or(TableSelection::None), cx);
    }
    state.refresh(cx);
    cx.notify();
}

/// Makes the columns shown as wide as the table together.
pub(super) fn fit_to_window(
    state: &mut TableState<GridDelegate>,
    cx: &mut Context<TableState<GridDelegate>>,
) {
    let delegate = state.delegate();
    let shown = delegate.layout.shown().to_vec();
    let columns = (0..shown.len()).filter_map(|position| delegate.laid_column(position));
    let (mut widths, mut pinned) = (Vec::new(), 0.);
    for column in columns {
        let width = f32::from(column.width);
        widths.push(width);
        if column.fixed.is_some() {
            pinned += width;
        }
    }
    // The pinned columns are beside what scrolls.
    let room = f32::from(state.horizontal_scroll_handle.bounds().size.width) + pinned - END;
    let fitted = fitted(&widths, room);
    lay_out(
        state,
        |layout| {
            for (column, width) in shown.into_iter().zip(fitted) {
                layout.set_width(column, width);
            }
        },
        cx,
    );
}

/// `widths` made larger or smaller together to fill `room`. None goes under the least
/// width, so that many columns still take more room than there is.
fn fitted(widths: &[f32], room: f32) -> Vec<f32> {
    let mut least = vec![false; widths.len()];
    loop {
        let free = widths.iter().zip(&least).filter(|(_, least)| !**least);
        let total: f32 = free.map(|(width, _)| width).sum();
        let taken = least.iter().filter(|least| **least).count() as f32 * MIN_WIDTH;
        let scale = (room - taken) / total;
        let mut again = false;
        for (width, least) in widths.iter().zip(&mut least) {
            if !*least && width * scale < MIN_WIDTH {
                *least = true;
                again = true;
            }
        }
        if !again {
            let fit = |(width, least): (&f32, &bool)| match least {
                true => MIN_WIDTH,
                false => (width * scale).floor(),
            };
            return widths.iter().zip(&least).map(fit).collect();
        }
    }
}

impl GridPanel {
    /// Takes the widths and the order the user drags the headers to.
    pub(super) fn on_layout(&self, grid: Div, cx: &mut Context<Self>) -> Div {
        // The table says that a width changed only when the button is released off the
        // handle, which stays under the pointer: with a single column there is no other
        // handle to hear it.
        grid.capture_any_mouse_up(cx.listener(|this, _, _, cx| this.keep_widths(cx)))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.keep_widths(cx)),
            )
    }

    /// Takes the widths that a drag of a separator, or a double click on it, left.
    fn keep_widths(&self, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate();
            let shown = delegate.layout.shown().iter().enumerate();
            let changed: Vec<_> = shown
                .filter_map(|(position, &column)| {
                    let width = state.col_width(position)?;
                    let known = delegate.laid_column(position)?.width;
                    (width != known).then_some((column, f32::from(width)))
                })
                .collect();
            let resize = |layout: &mut ColumnLayout| {
                for (column, width) in changed {
                    layout.set_width(column, width);
                }
            };
            lay_out(state, resize, cx);
        });
    }

    /// The table has moved the header alone. The delegate hears of it here and not in
    /// `move_column`, from where the selection is out of reach.
    pub(super) fn moved(
        &mut self,
        table: &Entity<TableState<GridDelegate>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        if let TableEvent::MoveColumn(from, to) = *event {
            table.update(cx, |state, cx| {
                lay_out(state, |layout| layout.move_to(from, to), cx);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_WIDTH, fitted};

    #[test]
    fn columns_fill_the_room_by_their_widths() {
        assert_eq!(fitted(&[100., 300.], 800.), [200., 600.]);
        assert_eq!(fitted(&[200., 200.], 300.), [150., 150.]);
        // What the narrow one does not give up, the others do.
        assert_eq!(fitted(&[80., 400., 400.], 472.), [MIN_WIDTH, 200., 200.]);
        assert_eq!(fitted(&[100., 100.], 50.), [MIN_WIDTH, MIN_WIDTH]);
        assert_eq!(fitted(&[], 50.), [0.; 0]);
    }
}

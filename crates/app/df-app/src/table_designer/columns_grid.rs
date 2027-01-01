//! All the columns of the table in one grid, which the folder of the columns shows. A cell
//! edits the draft through the same input or box as the form of its column.

use std::ops::Range;

use df_core::{DraftColumn, Part, Problem, TableDraft};
use df_driver_api::Engine;
use gpui_kit::component::table::{Table, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::component::{ChildElement, Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::form::{Slot, column_text};
use super::panes::outlined;
use super::{Node, TableDesigner};
use crate::theme::row_height;

/// Room for an input with its border, and the one that marks it.
const ROW: Pixels = px(32.);

/// What a cell shows of its row's column.
#[derive(Clone, Copy)]
enum Cell {
    Name,
    Text(Slot),
    NotNull,
    Identity,
}

impl Cell {
    /// The width of a cell or a heading: the texts share what the others leave.
    fn sized<T: Styled>(self, cell: T) -> T {
        match self {
            // Twice the others: it is the longest, and has an arrow.
            Self::Text(Slot::Type) => cell.flex_basis(relative(2.)).min_w(px(128.)),
            Self::Name | Self::Text(_) => cell.min_w(px(80.)),
            Self::NotNull => cell.w(px(64.)).min_w(px(64.)).flex_none(),
            Self::Identity => cell.w(px(104.)).flex_none(),
        }
    }
}

impl TableDesigner {
    fn cells(&self) -> Vec<Cell> {
        let comment = self.has_comments().then_some(Cell::Text(Slot::Comment));
        [
            Cell::Name,
            Cell::Text(Slot::Type),
            Cell::NotNull,
            Cell::Text(Slot::Default),
        ]
        .into_iter()
        .chain(comment)
        .chain([Cell::Identity])
        .collect()
    }

    pub(super) fn columns_grid(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let cells = self.cells();
        let headings = cells.iter().map(|&cell| {
            let label = match cell {
                Cell::Name => Slot::Name.label(),
                Cell::Text(slot) => slot.label(),
                Cell::NotNull => "Not null",
                Cell::Identity => self.identity_label(),
            };
            cell.sized(TableHead::new()).child(label)
        });
        let header = TableHeader::new().child(TableRow::new().children(headings));

        let header = Table::new()
            .id("designer-grid")
            .accessibility_label("Columns")
            .small()
            .flex_none()
            .child(header);

        // Only the rows in sight are drawn: each has several inputs.
        let rows = uniform_list(
            "designer-grid-rows",
            self.grid_nodes().len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                this.form.drawn = range.clone();
                let problems = this.draft.problems();
                let shown = this.grid_nodes().into_iter().enumerate();
                shown
                    .skip(range.start)
                    .take(range.len())
                    .filter_map(|(row, node)| this.grid_row(row, node, &problems, &cells, cx))
                    .collect()
            }),
        );
        let grid = v_flex()
            .size_full()
            .min_w(px(536.))
            .child(header)
            .child(rows.track_scroll(&self.form.scroll).flex_1().min_h_0());
        div()
            .id("designer-grid-scroll")
            .size_full()
            .overflow_x_scroll()
            .child(grid)
    }

    /// The columns of the tree, those removed too.
    fn grid_nodes(&self) -> Vec<Node> {
        let mut nodes = self.nodes();
        nodes.retain(|node| {
            matches!(
                node,
                Node::Item(Part::Column, _) | Node::Removed(Part::Column, _)
            )
        });
        nodes
    }

    /// Keeps the rows beside the one at `row` drawn, for Tab to find their inputs.
    pub(super) fn reveal(&self, row: usize) {
        let beside = if row <= self.form.drawn.start {
            row.saturating_sub(1)
        } else {
            (row + 1).min(self.grid_nodes().len() - 1)
        };
        self.form
            .scroll
            .scroll_to_item(beside, ScrollStrategy::Nearest);
    }

    fn grid_row(
        &self,
        row: usize,
        node: Node,
        problems: &[Problem],
        cells: &[Cell],
        cx: &mut Context<Self>,
    ) -> Option<TableRow> {
        // A removed one is told as the server had it.
        let (draft, at) = match node {
            Node::Item(_, at) => (&self.draft, at),
            Node::Removed(_, at) => (self.draft.original()?, at),
            Node::Table | Node::Folder(_) => return None,
        };
        let column = draft.columns.get(at)?;
        let own = problems.iter().filter(|problem| {
            node == Node::Item(Part::Column, problem.position) && problem.part == Some(Part::Column)
        });
        let wrong: Vec<_> = own.map(|problem| problem.field).collect();
        let removed = matches!(node, Node::Removed(..));
        let (color, state) = self.node_state(node, !wrong.is_empty(), cx);
        let height = row_height(ROW, cx);
        let cells = cells.iter().map(|&cell| {
            let content = match cell {
                Cell::Name => div()
                    .id(("designer-grid-name", row))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(format!("{}{state}", column.name))
                    .w_full()
                    .min_h(px(20.))
                    .truncate()
                    .cursor_pointer()
                    .when_some(color, |name, color| name.text_color(color))
                    .child(column.name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select(node, window, cx);
                    }))
                    .into_any_element(),
                Cell::Text(slot) => match self.form.input(node, slot) {
                    Some(input) => {
                        let wrong = slot.field().is_some_and(|field| wrong.contains(&field));
                        outlined(wrong, input.clone(), cx).into_any_element()
                    }
                    None => text(column_text(column, slot).clone()),
                },
                Cell::NotNull => {
                    let id = ("designer-grid-not-null", row);
                    let not_null = match node {
                        Node::Item(_, at) => self.not_null_box(id, at, column, cx),
                        _ => self.checkbox(id, column.not_null, true, |_, _| {}, cx),
                    };
                    let label = format!("{} not null", column.name);
                    not_null.accessibility_label(label).into_any_element()
                }
                Cell::Identity => text(self.identity_text(draft, column)),
            };
            cell.sized(TableCell::new()).child(content)
        });
        let line = TableRow::new()
            .with_ix(row)
            .small()
            .h(height)
            .when(removed, |row| row.line_through())
            .when_some(color.filter(|_| removed), |row, color| {
                row.text_color(color)
            })
            .children(cells);
        Some(line)
    }

    /// How the server numbers the rows by this column of `draft`, if it does.
    fn identity_text(&self, draft: &TableDraft, column: &DraftColumn) -> &'static str {
        let identity = column.identity.as_ref();
        match identity.filter(|_| draft.has_identity(self.engine, column)) {
            None => "",
            Some(identity) if self.engine == Engine::Postgres && identity.always => "always",
            Some(_) if self.engine == Engine::Postgres => "by default",
            Some(_) => "yes",
        }
    }
}

/// A text that is only read.
fn text(text: impl Into<SharedString>) -> AnyElement {
    div()
        .w_full()
        .truncate()
        .child(text.into())
        .into_any_element()
}

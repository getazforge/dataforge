//! All the columns of the table in one grid, which the folder of the columns shows. A cell
//! edits the draft through the same input or box as the form of its column.

use df_core::{DraftColumn, Field, Part, TableDraft};
use df_driver_api::Engine;
use gpui_kit::component::Sizable;
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::form::{Slot, column_text};
use super::identity::{ALWAYS, BY_DEFAULT};
use super::panes::outlined;
use super::{Node, TableDesigner};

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
            Self::Name | Self::Text(Slot::Type) => cell.min_w(px(104.)),
            Self::Text(_) => cell.min_w(px(80.)),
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

        let problems = self.draft.problems();
        let mut rows = Vec::new();
        for (at, column) in self.draft.columns.iter().enumerate() {
            let own = problems
                .iter()
                .filter(|problem| problem.part == Some(Part::Column) && problem.position == at);
            let wrong: Vec<_> = own.map(|problem| problem.field).collect();
            let node = Node::Item(Part::Column, at);
            rows.push(self.grid_row(rows.len(), node, (&self.draft, column), &wrong, &cells, cx));
        }
        if let Some(original) = self.draft.original() {
            for at in self.draft.removed(Part::Column) {
                let node = Node::Removed(Part::Column, at);
                let column = (original, &original.columns[at]);
                rows.push(self.grid_row(rows.len(), node, column, &[], &cells, cx));
            }
        }
        let table = Table::new()
            .id("designer-grid")
            .accessibility_label("Columns")
            .small()
            .min_w(px(536.))
            .child(header)
            .child(TableBody::new().children(rows));
        div()
            .id("designer-grid-scroll")
            .overflow_x_scroll()
            .child(table)
    }

    /// The row of `column`, which is one of `draft`: the design, or for a removed one the
    /// table as it was read.
    fn grid_row(
        &self,
        row: usize,
        node: Node,
        (draft, column): (&TableDraft, &DraftColumn),
        wrong: &[Field],
        cells: &[Cell],
        cx: &mut Context<Self>,
    ) -> TableRow {
        let removed = matches!(node, Node::Removed(..));
        let (color, state) = self.node_state(node, !wrong.is_empty(), cx);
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
                Cell::Text(slot) => match self.input_of(node, slot) {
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
        TableRow::new()
            .when(removed, |row| row.line_through())
            .when_some(color.filter(|_| removed), |row, color| {
                row.text_color(color)
            })
            .children(cells)
    }

    /// How the server numbers the rows by this column of `draft`, if it does.
    fn identity_text(&self, draft: &TableDraft, column: &DraftColumn) -> &'static str {
        let identity = column.identity.as_ref();
        match identity.filter(|_| draft.has_identity(self.engine, column)) {
            None => "",
            Some(identity) if self.engine == Engine::Postgres && identity.always => ALWAYS,
            Some(_) if self.engine == Engine::Postgres => BY_DEFAULT,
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

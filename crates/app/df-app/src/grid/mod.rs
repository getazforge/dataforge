//! A grid with its toolbar above it: an open table, or one result of a console.

mod changes;
#[cfg(test)]
mod clone_tests;
mod column;
mod column_copy;
#[cfg(test)]
mod column_copy_tests;
#[cfg(test)]
mod command_tests;
mod commands;
mod copy;
#[cfg(test)]
mod copy_tests;
mod count;
mod delegate;
#[cfg(test)]
mod edit_tests;
mod editor;
mod export;
#[cfg(test)]
mod export_tests;
mod filter;
mod gutter;
mod navigate;
#[cfg(test)]
mod navigate_tests;
mod pages;
mod paging;
mod preview;
mod range;
#[cfg(test)]
mod range_tests;
#[cfg(test)]
mod row_tests;
mod rows;
mod shown;
mod submit;
#[cfg(test)]
mod submit_tests;
mod switch;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
mod toolbar;

use df_driver_api::{Engine, RowSet};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{Sizable, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
pub use commands::{RowCommand, takes_row_commands};
use delegate::GridDelegate;
use editor::{EditCell, SubmitChanges};
use filter::FilterFields;
pub use range::SelectionSummary;
use range::Summary;

pub struct GridPanel {
    table: Entity<TableState<GridDelegate>>,
    fields: FilterFields,
    /// What the fields were typed for; see `GridDelegate::opened`.
    fields_for: u64,
    fields_shown: bool,
    summary: Summary,
    _observe_table: Subscription,
}

impl GridPanel {
    pub fn new(
        backend: Backend,
        engine: Engine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        editor::bind_keys(cx);
        let delegate = GridDelegate::new(backend, engine);
        // Cells are selected, to be edited or copied; a row is, from the margin at
        // its start.
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .cell_selectable(true)
                .row_selectable(true)
                .row_header(true)
        });
        // The toolbar above the table follows the delegate, and another table
        // starts with empty fields.
        let observe_table = cx.observe_in(&table, window, |this, table, window, cx| {
            let opened = table.read(cx).delegate().opened;
            if this.fields_for != opened {
                this.fields_for = opened;
                this.fields.clear(window, cx);
            }
            let (preview, switch) = table.update(cx, |state, _| {
                let selection = state.selection();
                let delegate = state.delegate_mut();
                delegate.extent.follow(selection);
                (delegate.preview.take(), delegate.switch.take())
            });
            this.summary.follow(table.read(cx), cx);
            if let Some(statements) = preview {
                this.show_preview(&statements, window, cx);
            }
            if let Some(switch) = switch {
                this.follow(switch, window, cx);
            }
            cx.notify();
        });
        Self {
            table,
            fields: FilterFields::new(window, cx),
            fields_for: 0,
            fields_shown: true,
            summary: Summary::default(),
            _observe_table: observe_table,
        }
    }

    /// The open table as `schema.table`, once one was opened.
    pub fn table_name(&self, cx: &App) -> Option<SharedString> {
        let name = self.table.read(cx).delegate().table_name.as_ref();
        name.map(|(schema, table)| format!("{schema}.{table}").into())
    }

    pub fn show_result(&mut self, rows: &RowSet, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().show_result(rows);
            state.refresh(cx);
            state.scroll_to_row(0, cx);
        });
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let (filter, order) = self.fields.clauses(cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().apply_filter(&filter, &order, cx);
        });
    }
}

impl Render for GridPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.toolbar(cx).into_any_element();
        let failure = self.failure(cx);
        let is_table = self.table.read(cx).delegate().table_rows().is_some();
        let fields =
            (is_table && self.fields_shown).then(|| self.fields.render(cx).into_any_element());
        let grid = div()
            .key_context(editor::CONTEXT)
            .on_action(cx.listener(|this, _: &EditCell, window, cx| {
                this.open_editor(None, window, cx);
            }))
            .on_action(cx.listener(Self::set_null))
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(|this, _: &SubmitChanges, window, cx| {
                this.submit(window, cx);
            }))
            .on_key_down(cx.listener(Self::type_on_cell))
            .flex_1()
            .min_h_0()
            .child(DataTable::new(&self.table).xsmall().bordered(false));
        let grid = self.on_ranges(grid, cx);
        // A query's result has no rows to add or delete.
        let grid = if is_table {
            self.on_row_commands(grid, cx)
        } else {
            grid
        };
        v_flex()
            .size_full()
            .child(toolbar)
            .children(failure)
            .children(fields)
            .child(grid)
    }
}

//! A grid with a status line above it: an open table, or one result of a console.

mod changes;
#[cfg(test)]
mod clone_tests;
mod column_copy;
#[cfg(test)]
mod column_copy_tests;
#[cfg(test)]
mod command_tests;
mod commands;
mod controls;
mod copy;
#[cfg(test)]
mod copy_tests;
mod count;
mod delegate;
#[cfg(test)]
mod edit_tests;
mod editor;
mod filter;
mod pages;
mod paging;
mod preview;
#[cfg(test)]
mod row_tests;
mod rows;
mod switch;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;

use df_driver_api::{Engine, RowSet};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
pub use commands::{RowCommand, takes_row_commands};
use delegate::{Count, GridDelegate, Status};
use editor::{EditCell, SubmitChanges};
use filter::FilterFields;

pub struct GridPanel {
    table: Entity<TableState<GridDelegate>>,
    fields: FilterFields,
    /// What the fields were typed for; see `GridDelegate::opened`.
    fields_for: u64,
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
        // The status line above the table follows the delegate, and another table
        // starts with empty fields.
        let observe_table = cx.observe_in(&table, window, |this, table, window, cx| {
            let opened = table.read(cx).delegate().opened;
            if this.fields_for != opened {
                this.fields_for = opened;
                this.fields.clear(window, cx);
            }
            let (preview, switch) = table.update(cx, |state, _| {
                let delegate = state.delegate_mut();
                (delegate.preview.take(), delegate.switch.take())
            });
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

    fn status_line(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let delegate = self.table.read(cx).delegate();
        let (text, color) = match &delegate.status {
            Status::Idle(text) => (text.clone(), cx.theme().muted_foreground),
            Status::Busy(action) => (format!("{action}…"), cx.theme().muted_foreground),
            Status::Error(message) => (message.clone(), cx.theme().danger),
        };
        let rows = delegate
            .table_rows()
            .map(|(held, known, more)| match delegate.count {
                Count::Total(total) => format!("{total} rows, {held} held"),
                _ if more => format!("{known}+ rows read, {held} held"),
                _ => format!("{known} rows read, {held} held"),
            });
        let title = delegate.title.clone();
        h_flex()
            // A server's error is long: it goes below the buttons rather than off screen.
            .flex_wrap()
            .gap_3()
            .px_2()
            .py_1()
            .text_sm()
            .child(title)
            .children(rows.map(|rows| label("grid-rows", rows)))
            .children(self.count_control(cx))
            .children(self.row_controls(cx))
            .children(self.pending_controls(cx))
            .child(label("grid-status", text).text_color(color))
    }

    /// Counts the rows while their total is unknown, and stops the count that runs.
    fn count_control(&self, cx: &mut Context<Self>) -> Option<Button> {
        let delegate = self.table.read(cx).delegate();
        let (_, _, more) = delegate.table_rows()?;
        let button = match delegate.count {
            Count::Running => Button::new("stop-count").label("Stop").on_click(
                cx.listener(|this, _, _, cx| this.table.read(cx).delegate().stop_count()),
            ),
            Count::Unknown if more && !delegate.is_applying() => Button::new("count-rows")
                .label("Count rows")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.table.update(cx, |state, cx| {
                        state.delegate_mut().count_rows(cx);
                    });
                })),
            Count::Unknown | Count::Total(_) => return None,
        };
        Some(button.ghost().xsmall())
    }
}

fn label(id: &'static str, text: String) -> impl IntoElement + Styled {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

impl Render for GridPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status_line = self.status_line(cx).into_any_element();
        let is_table = self.table.read(cx).delegate().table_rows().is_some();
        let fields = is_table.then(|| self.fields.render(cx).into_any_element());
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
            .child(DataTable::new(&self.table).small().bordered(false));
        // A query's result has no rows to add or delete.
        let grid = if is_table {
            self.on_row_commands(grid, cx)
        } else {
            grid
        };
        v_flex()
            .size_full()
            .child(status_line)
            .children(fields)
            .child(grid)
    }
}

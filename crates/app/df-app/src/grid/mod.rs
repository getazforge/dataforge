//! A grid with its toolbar above it: an open table, or one result of a console.

mod cell_file;
#[cfg(test)]
mod cell_file_tests;
mod cell_menu;
mod changes;
mod clauses;
#[cfg(test)]
mod clauses_tests;
#[cfg(test)]
mod clone_tests;
mod column;
mod column_copy;
#[cfg(test)]
mod column_copy_tests;
mod column_menu;
#[cfg(test)]
mod command_tests;
mod commands;
mod copy;
#[cfg(test)]
mod copy_tests;
mod count;
mod delegate;
#[cfg(test)]
mod documents_tests;
#[cfg(test)]
mod edit_pending_tests;
#[cfg(test)]
mod edit_tests;
mod editor;
mod export;
#[cfg(test)]
mod export_tests;
mod failed;
#[cfg(test)]
mod failed_tests;
mod filter;
mod go_to_row;
#[cfg(test)]
mod go_to_row_tests;
mod gutter;
mod layout;
#[cfg(test)]
mod layout_moved_tests;
#[cfg(test)]
mod layout_saved_tests;
#[cfg(test)]
mod layout_tests;
mod look;
mod manage_columns;
mod navigate;
#[cfg(test)]
mod navigate_tests;
mod pages;
mod paging;
mod paste;
#[cfg(test)]
mod paste_tests;
mod preview;
mod range;
#[cfg(test)]
mod range_tests;
mod record;
#[cfg(test)]
mod record_tests;
mod related;
#[cfg(test)]
mod related_tests;
#[cfg(test)]
mod row_tests;
mod rows;
mod set_to_sql;
#[cfg(test)]
mod set_to_sql_tests;
#[cfg(test)]
mod settings_tests;
mod shown;
mod submit;
#[cfg(test)]
mod submit_tests;
mod switch;
#[cfg(test)]
mod switch_tests;
mod table_delegate;
#[cfg(test)]
pub(crate) mod tests;
mod toolbar;
mod value;
mod views;

use df_driver_api::{Engine, RowSet};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
use crate::preferences::{self, Preferences};
pub use commands::{GridCommand, Takes};
use commands::{ManageColumns, RecordView};
use delegate::GridDelegate;
use editor::{EditCell, SubmitChanges};
use filter::FilterFields;
pub(crate) use gutter::TINT;
use look::Look;
use navigate::reveal;
pub use range::SelectionSummary;
use range::Summary;
use record::Record;
pub use switch::TableName;
use value::{ShowValue, ValuePane};
use views::{Mode, View};

/// The height of the header at the usual font size.
const HEADER: Pixels = px(26.);

pub struct GridPanel {
    table: Entity<TableState<GridDelegate>>,
    fields: FilterFields,
    /// What the fields were typed for; see `GridDelegate::opened`.
    fields_for: u64,
    fields_shown: bool,
    /// The WHERE and ORDER BY this table is to have once it is open.
    first_filter: Option<(TableName, (String, String))>,
    summary: Summary,
    mode: Mode,
    transposed: bool,
    /// What `mode` and `transposed` ask for.
    view: View,
    /// Open beside the rows.
    record: Option<Record>,
    /// Open at the right of all that, with what it asks for.
    value: Option<(Entity<ValuePane>, [Subscription; 2])>,
    /// The record's selected field is to be edited once a change is staged.
    field_waits: bool,
    /// Listens to the dialog that asks for a row number.
    row_prompt: Option<Subscription>,
    _follow_table: [Subscription; 2],
    _follow_settings: Subscription,
}

impl GridPanel {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        editor::bind_keys(cx);
        let delegate = GridDelegate::new(backend, Look::of(preferences::get(cx)));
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
        let shown = cx.observe_in(&table, window, |this, table, window, cx| {
            let opened = table.read(cx).delegate().opened;
            if this.fields_for != opened {
                this.fields_for = opened;
                this.fields.set("", "", window, cx);
            }
            if let Some((filter, order)) = this.take_first_filter(cx) {
                this.fields.set(&filter, &order, window, cx);
                this.apply_filter(cx);
            }
            this.follow_order(cx);
            let (preview, switch, ask, value) = table.update(cx, |state, _| {
                let selection = state.selection();
                let delegate = state.delegate_mut();
                delegate.extent.follow(selection);
                let ask = delegate.ask.take();
                let value = std::mem::take(&mut delegate.show_value);
                (delegate.preview.take(), delegate.switch.take(), ask, value)
            });
            this.summary.follow(table.read(cx), cx);
            this.follow_view(window, cx);
            this.follow_field(window, cx);
            this.follow_value(window, cx);
            if value {
                this.open_value(window, cx);
            }
            if let Some(statements) = preview {
                this.show_preview(&statements, window, cx);
            }
            if let Some(switch) = switch {
                this.follow(switch, window, cx);
            }
            if let Some(ask) = ask {
                this.change_clauses(&ask, window, cx);
            }
            cx.notify();
        });
        let moved = cx.subscribe(&table, |this, table, event, cx| {
            this.moved(&table, event, cx);
        });
        let mut panel = Self {
            table,
            fields: FilterFields::new(window, cx),
            fields_for: 0,
            fields_shown: true,
            first_filter: None,
            summary: Summary::default(),
            mode: Mode::default(),
            transposed: false,
            view: View::Table,
            record: None,
            value: None,
            field_waits: false,
            row_prompt: None,
            _follow_table: [shown, moved],
            _follow_settings: cx.observe_global::<Preferences>(Self::follow_settings),
        };
        panel.restore_value(window, cx);
        panel
    }

    /// The engine of the source the rows are read from.
    pub fn engine(&self, cx: &App) -> Engine {
        self.table.read(cx).delegate().engine
    }

    /// The data source's name; empty without one.
    pub fn source_name(&self, cx: &App) -> String {
        self.table.read(cx).delegate().backend.source_name()
    }

    /// The open table as `schema.table`, once one was opened.
    pub fn table_name(&self, cx: &App) -> Option<SharedString> {
        Some(self.open(cx)?.to_string().into())
    }

    /// The open table.
    pub fn open<'a>(&self, cx: &'a App) -> Option<&'a TableName> {
        self.table.read(cx).delegate().table_name.as_ref()
    }

    /// Sends what follows to `backend`, for the grid of a console.
    pub fn follow_source(&mut self, backend: &Backend, cx: &mut Context<Self>) {
        self.table
            .update(cx, |state, _| state.delegate_mut().follow_source(backend));
    }

    /// Whether changes to the open table are not on the server yet.
    pub fn has_unsent_changes(&self, cx: &App) -> bool {
        self.table.read(cx).delegate().has_unsent_changes()
    }

    /// The session of the open table ended, and the changes pending on it with it.
    pub fn disconnected(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().disconnected();
            state.refresh(cx);
        });
    }

    /// The source of the open table is another now: the table is read there, filtered and
    /// sorted as it was. One the user disconnected stays so.
    pub fn source_changed(&mut self, cx: &mut Context<Self>) {
        let delegate = self.table.read(cx).delegate();
        let Some(to) = delegate
            .table_name
            .clone()
            .filter(|_| !delegate.disconnected)
        else {
            return;
        };
        // After a failure there are none, and those from before still wait.
        if delegate.clauses != Default::default() {
            self.first_filter = Some((to.clone(), delegate.clauses.clone()));
        }
        self.show_table(&to, cx);
    }

    pub fn show_result(&mut self, rows: &RowSet, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().show_result(rows);
            state.refresh(cx);
            reveal(state, 0, cx);
        });
    }

    fn has_columns(&self, cx: &App) -> bool {
        !self.table.read(cx).delegate().columns.is_empty()
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let (filter, order) = self.fields.clauses(cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().apply_filter(&filter, &order, cx);
        });
    }
}

impl Render for GridPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.toolbar(cx).into_any_element();
        let failure = self.failure(cx);
        let delegate = self.table.read(cx).delegate();
        let (is_table, engine) = (delegate.table_rows().is_some(), delegate.engine);
        let fields = (is_table && self.fields_shown)
            .then(|| self.fields.render(engine, cx).into_any_element());
        let rows = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_view(cx));
        let record = self.render_record(window, cx);
        let grid = h_flex()
            .key_context(editor::CONTEXT)
            .on_action(cx.listener(|this, _: &EditCell, window, cx| {
                this.open_editor(None, window, cx);
            }))
            .on_action(cx.listener(Self::set_null))
            .on_action(cx.listener(|this, _: &SubmitChanges, window, cx| {
                this.submit(window, cx);
            }))
            .on_key_down(cx.listener(Self::type_on_cell))
            .flex_1()
            .min_h_0()
            .child(rows)
            .children(record);
        let grid = self.on_ranges(self.on_layout(grid, cx), cx);
        let grid = self.on_clipboard(grid, cx);
        let grid = if self.has_columns(cx) {
            grid.on_action(cx.listener(|this, _: &ManageColumns, window, cx| {
                this.manage_columns(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecordView, window, cx| {
                this.toggle_record(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowValue, window, cx| {
                this.show_value(window, cx);
            }))
        } else {
            grid
        };
        // A query's result has no rows to add or delete.
        let grid = if is_table {
            self.on_row_commands(grid, cx)
        } else {
            grid
        };
        let grid = self.on_go_to_row(grid, cx);
        let grid = self.on_order_commands(self.on_cell_menu(grid, cx), cx);
        let grid = self.beside_value(grid, cx);
        v_flex()
            .size_full()
            .child(toolbar)
            .children(failure)
            .children(fields)
            .child(grid)
    }
}

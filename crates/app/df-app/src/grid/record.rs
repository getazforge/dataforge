//! The record: the selected row as a form beside the grid, a field for each column
//! shown. Its fields are the grid's cells, so they show the same pending changes and are
//! edited by the same editor.

use gpui_kit::assets::IconName;
use gpui_kit::base::actions::{Cancel, SelectDown, SelectNextColumn, SelectPrevColumn, SelectUp};
use gpui_kit::component::table::{TableDelegate, TableSelection};
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use df_core::keymap::Action;

use super::GridPanel;
use super::column::heading;
use super::editor::{Surface, Then, focus_cells};
use super::gutter::TINT;
use super::look::row_height;
use super::navigate::reveal;
use super::rows::selected;
use super::toolbar::label;
use super::views::View;
use crate::icons::{action_button, icon_button};
use crate::preferences;

const WIDTH: Pixels = px(320.);
/// The key context of the record; its keys are those of a table on its side.
const CONTEXT: &str = "GridRecord";

pub(super) struct Record {
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Record {
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectPrevColumn, Some(CONTEXT)),
        KeyBinding::new("right", SelectNextColumn, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

impl GridPanel {
    /// Opens the record of the selected row, or of the first one on screen; or closes it.
    pub(super) fn toggle_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Stay, window, cx);
        if self.table.read(cx).delegate().editor.is_some() {
            return;
        }
        if self.record.take().is_some() {
            self.drop_hidden_selection(cx);
            self.table
                .update(cx, |state, cx| focus_cells(state, window, cx));
        } else {
            let record = Record {
                focus: cx.focus_handle().tab_stop(true),
                scroll: ScrollHandle::new(),
            };
            record.focus(window, cx);
            self.record = Some(record);
            if self.record_row(cx).is_none() {
                let first = self.table.read(cx).delegate().visible.start as usize;
                self.show_record(first, window, cx);
            }
            self.scroll_to_field(cx);
        }
        cx.notify();
    }

    /// The row the record is of.
    fn record_row(&self, cx: &App) -> Option<usize> {
        let table = self.table.read(cx);
        let (row, _) = selected(table.selection())?;
        (row < table.delegate().row_count()).then_some(row)
    }

    /// Selects the row, in the column selected before, and scrolls to it.
    fn show_record(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            let rows = state.delegate().row_count();
            if row >= rows {
                return;
            }
            let selection = match state.selection() {
                TableSelection::Cell(_, position) => TableSelection::Cell(row, position),
                _ => TableSelection::Row(row),
            };
            state.set_selection(selection, cx);
            reveal(state, row, cx);
            // The view on screen may not come near enough to the end to ask for more.
            if row + 1 == rows && state.delegate().has_more(cx) {
                state.delegate_mut().load_more(window, cx);
            }
        });
    }

    fn step_record(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        // Still open: it is broken.
        if self.table.read(cx).delegate().editor.is_some() {
            return;
        }
        let row = self.record_row(cx).map(|row| row.checked_add_signed(by));
        if let Some(row) = row.unwrap_or(Some(0)) {
            self.show_record(row, window, cx);
        }
    }

    fn step_field(&mut self, by: isize, cx: &mut Context<Self>) {
        // An open editor's cell stays the selected one.
        let (Some(row), None) = (self.record_row(cx), &self.table.read(cx).delegate().editor)
        else {
            return;
        };
        self.table.update(cx, |state, cx| {
            let position = match state.selected_cell() {
                Some((_, position)) => position.checked_add_signed(by),
                None => Some(0),
            };
            let position = position.filter(|&at| at < state.delegate().layout.shown().len());
            if let Some(position) = position {
                state.set_selected_cell(row, position, cx);
            }
        });
        self.scroll_to_field(cx);
    }

    fn scroll_to_field(&self, cx: &App) {
        if let (Some(record), Some((_, position))) =
            (&self.record, self.table.read(cx).selected_cell())
        {
            record.scroll.scroll_to_item(position);
        }
    }

    /// Opens the editor of the selected field, after the change on its way if there is
    /// one.
    pub(super) fn edit_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_field(cx);
        self.field_waits = self.table.read(cx).delegate().writing;
        if !self.field_waits {
            self.open_editor(None, window, cx);
        }
    }

    /// Goes on with the field that waited for a change to be staged.
    pub(super) fn follow_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field_waits && !self.table.read(cx).delegate().writing {
            self.field_waits = false;
            // The user may have gone elsewhere since.
            if self.record.as_ref().is_some_and(|r| r.is_focused(window)) {
                self.open_editor(None, window, cx);
            }
        }
    }

    pub(super) fn record_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        action_button(
            "record-view",
            IconName::LayoutList,
            "Record view",
            Action::RecordView,
            cx,
        )
        .selected(self.record.is_some())
        .on_click(cx.listener(|this, _, window, cx| this.toggle_record(window, cx)))
    }

    pub(super) fn render_record(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let record = self.record.as_ref()?;
        let row = self.record_row(cx);
        let fields = row.map_or_else(Vec::new, |row| self.fields_of(row, window, cx));
        let panel = v_flex()
            .id("record")
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&record.focus)
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.step_field(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.step_field(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevColumn, window, cx| {
                this.step_record(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNextColumn, window, cx| {
                this.step_record(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                this.toggle_record(window, cx);
            }))
            .flex_none()
            .w(WIDTH)
            .h_full()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(self.record_bar(row, cx))
            .child(
                v_flex()
                    .id("record-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&record.scroll)
                    .p_2()
                    .gap_2()
                    .children(fields),
            );
        Some(panel)
    }

    /// Which row it is, and the buttons to the ones beside it.
    fn record_bar(&self, row: Option<usize>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let delegate = self.table.read(cx).delegate();
        let last = row.is_none_or(|row| row + 1 >= delegate.row_count());
        let text = row.map_or_else(String::new, |row| format!("Row {}", row + 1));
        let color = row.map(|row| delegate.number_color(row, cx));
        let step = |id, icon, name, by, enabled: bool| {
            icon_button(id, icon, name)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| this.step_record(by, window, cx)))
        };
        h_flex()
            .flex_none()
            .gap_0p5()
            .px_2()
            .py_0p5()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                label("record-row", text)
                    .flex_1()
                    .when_some(color, Styled::text_color),
            )
            .child(step(
                "record-previous",
                IconName::ChevronUp,
                "Previous row",
                -1,
                row.is_some_and(|row| row > 0),
            ))
            .child(step(
                "record-next",
                IconName::ChevronDown,
                "Next row",
                1,
                !last,
            ))
            .child(
                icon_button("record-close", IconName::Close, "Close")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_record(window, cx))),
            )
    }

    fn fields_of(
        &self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let height = row_height(preferences::get(cx));
        let positions = self.table.read(cx).delegate().layout.shown().len();
        (0..positions)
            .filter_map(|position| {
                let (name, title, text, cell, change, active) =
                    self.table.update(cx, |state, cx| {
                        let active = state.selected_cell() == Some((row, position));
                        let delegate = state.delegate();
                        let column = delegate.layout.source(position)?;
                        let shown = delegate.cell(row, column);
                        Some((
                            delegate.schema.get(column)?.name.clone(),
                            heading(column, delegate, cx),
                            delegate.line(column, &shown),
                            delegate.render_cell(row, column, shown, Surface::Record, window, cx),
                            delegate.row_color(row, cx),
                            active,
                        ))
                    })?;
                let theme = cx.theme();
                let border = if active { theme.ring } else { theme.border };
                let value = div()
                    .id(("record-field", position))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(format!("{name}: {text}"))
                    .h(height)
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(border)
                    .when_some(change, |value, color| value.bg(color.opacity(TINT)))
                    .child(cell)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.click_field(row, position, window, cx);
                    }));
                let field = v_flex()
                    .flex_none()
                    .children(title.map(|title| title.h_6()));
                Some(field.child(value).into_any_element())
            })
            .collect()
    }

    fn click_field(
        &mut self,
        row: usize,
        position: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delegate = self.table.read(cx).delegate();
        let column = delegate.layout.source(position);
        // The click was in its editor.
        if column.is_some_and(|c| delegate.editor_at(row, c, Surface::Record).is_some()) {
            return;
        }
        // The click may come before the blur of the field left.
        self.commit_editor(Then::Stay, window, cx);
        if self.table.read(cx).delegate().editor.is_some() {
            return;
        }
        if let Some(record) = &self.record {
            record.focus(window, cx);
        }
        self.table
            .update(cx, |state, cx| state.set_selected_cell(row, position, cx));
        self.edit_field(window, cx);
    }

    /// Whether neither the view nor the record shows what is selected.
    pub(super) fn hides_selection(&self) -> bool {
        self.record.is_none() && matches!(self.view, View::Text(_))
    }

    /// Lets go of a selection that neither the view nor the record shows, for a command
    /// not to change a row out of sight.
    pub(super) fn drop_hidden_selection(&self, cx: &mut Context<Self>) {
        if self.hides_selection() {
            self.table.update(cx, |state, cx| state.clear_selection(cx));
        }
    }
}

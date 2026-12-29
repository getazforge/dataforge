//! How a cell looks: its text, marked while a change of it or of its row is pending, or
//! its editor.

use std::cell::Cell as Flag;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::input::{Editor as TextEditor, Enter, Escape, IndentInline, Input};
use gpui_kit::component::{ActiveTheme, IndexPath, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Editor, Field, Surface, Then};
use crate::grid::column::{Holds, PADDING};
use crate::grid::delegate::{GridDelegate, Source};
use crate::grid::gutter::TINT;
use crate::grid::look::in_cell_font;
use crate::grid::rows::Place;
use crate::grid::shown::Shown;

const LIST_WIDTH: Pixels = px(220.);
const NESTED_WIDTH: Pixels = px(480.);
const LIST_HEIGHT: Pixels = px(240.);

impl GridDelegate {
    fn is_edited(&self, row: usize, column: usize) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.edit(row as u64, column).is_some())
    }

    /// The open editor, when it is this cell's on `surface`.
    pub(in crate::grid) fn editor_at(
        &self,
        row: usize,
        column: usize,
        surface: Surface,
    ) -> Option<&Editor> {
        self.editor.as_ref().filter(|editor| {
            let at = (editor.cell.row, editor.cell.column, editor.surface);
            at == (self.place(row), column, surface)
        })
    }

    /// A cell: its text, marked while a change of it is pending, or its editor.
    pub(in crate::grid) fn render_cell(
        &self,
        row: usize,
        column: usize,
        shown: Shown,
        surface: Surface,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if let Some(editor) = self.editor_at(row, column, surface) {
            return editor.render(&shown, window, cx);
        }
        let cell = self.text_cell(column, shown, cx);
        // The colour of a new or deleted row is the row's; see `gutter`.
        let mark = if matches!(self.place(row), Place::New(_)) {
            "new"
        } else if self.is_deleted(row) {
            "deleted"
        } else if self.is_edited(row, column) {
            "pending"
        } else {
            return cell.into_any_element();
        };
        cell.id(SharedString::from(format!("{mark}-{row}-{column}")))
            .test_support()
            .when(mark == "deleted", |cell| cell.line_through())
            .when(mark == "pending", |cell| {
                cell.bg(cx.theme().warning.opacity(TINT))
            })
            .into_any_element()
    }

    /// The text at the side its column's type takes; what is no value is muted.
    fn text_cell(&self, column: usize, shown: Shown, cx: &App) -> Div {
        let theme = cx.theme();
        let number = self.holds(column) == Holds::Number;
        let cell = in_cell_font(h_flex(), cx)
            .size_full()
            .px(PADDING)
            .when(number, |cell| cell.justify_end());
        let line = self.line(column, &shown);
        match shown {
            Shown::Value(_) => cell.child(div().min_w_0().truncate().child(line)),
            Shown::Word(_) => cell.italic().text_color(theme.muted_foreground).child(line),
        }
    }
}

impl Editor {
    fn render(&self, shown: &Shown, window: &mut Window, cx: &mut App) -> AnyElement {
        let current = match shown {
            Shown::Value(value) => Some(value.as_ref()),
            Shown::Word(_) => None,
        };
        match &self.field {
            Field::Text(input) => self
                .keys(div().id("grid-editor"), false)
                .test_support()
                .size_full()
                .child(
                    in_cell_font(Input::new(input).xsmall(), cx)
                        .h_full()
                        // Of its font: the field's own is of the window's.
                        .line_height(relative(1.25))
                        .aria_label("Value"),
                )
                .into_any_element(),
            Field::Nested(input) => {
                let panel = self.panel.clone();
                let done = Button::new("grid-editor-done")
                    .label("Done")
                    .primary()
                    .small()
                    .on_click(move |_, window, cx| {
                        // The panel is gone only with its window.
                        let _ = panel.update(cx, |panel, cx| {
                            panel.commit_editor(Then::Grid, window, cx);
                        });
                    });
                let popup = self
                    .keys(v_flex().id("grid-editor"), true)
                    .test_support()
                    .occlude()
                    .w(NESTED_WIDTH)
                    .h(LIST_HEIGHT)
                    .p_1()
                    .gap_1()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(TextEditor::new(input).aria_label("Value").size_full()),
                    )
                    .child(h_flex().justify_end().child(done));
                div()
                    .size_full()
                    .child(deferred(anchored().snap_to_window().child(popup)).with_priority(1))
                    .into_any_element()
            }
            Field::Labels(state, labels, placed) => {
                self.place(state, labels, placed, current, window, cx);
                let panel = self.panel.clone();
                let outside = self.panel.clone();
                let items = labels.iter().map(|label| {
                    CommandItem::new()
                        .label(label.clone())
                        .checked(Some(label.as_str()) == current)
                });
                let list = Command::new(state)
                    .max_h(LIST_HEIGHT)
                    .placeholder("Search")
                    .items(items)
                    .on_confirm(move |index, window, cx| {
                        // The panel is gone only with its window.
                        let _ = panel.update(cx, |panel, cx| {
                            panel.commit_label(index.row, window, cx);
                        });
                    });
                let popup = self
                    .keys(div().id("grid-editor"), false)
                    .test_support()
                    .occlude()
                    .w(LIST_WIDTH)
                    .on_mouse_down_out(move |_, window, cx| {
                        let _ = outside.update(cx, |panel, cx| {
                            panel.cancel_editor(Then::Stay, window, cx);
                        });
                    })
                    .child(list);
                in_cell_font(div(), cx)
                    .size_full()
                    .child(shown.text())
                    .child(deferred(anchored().snap_to_window().child(popup)).with_priority(1))
                    .into_any_element()
            }
        }
    }

    /// Moves the list to the current label once it holds the labels.
    fn place(
        &self,
        state: &Entity<CommandState>,
        labels: &[String],
        placed: &Rc<Flag<bool>>,
        current: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if placed.replace(true) {
            return;
        }
        let Some(row) = labels
            .iter()
            .position(|label| Some(label.as_str()) == current)
        else {
            return;
        };
        let state = state.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| {
                state.set_selected_index(Some(IndexPath::default().row(row)), window, cx);
            });
        });
    }

    /// Enter and Tab commit, Escape cancels, ahead of what the field does with them. A
    /// field that `breaks_lines` keeps both keys, and commits on Ctrl or Cmd with Enter.
    fn keys(&self, element: Stateful<Div>, breaks_lines: bool) -> Stateful<Div> {
        let [enter, tab, escape] = [(); 3].map(|()| self.panel.clone());
        element
            .capture_action(move |action: &Enter, window, cx| {
                if breaks_lines && !action.secondary {
                    return;
                }
                cx.stop_propagation();
                let _ = enter.update(cx, |panel, cx| panel.commit_editor(Then::Grid, window, cx));
            })
            .capture_action(move |_: &IndentInline, window, cx| {
                if breaks_lines {
                    return;
                }
                cx.stop_propagation();
                let _ = tab.update(cx, |panel, cx| panel.commit_editor(Then::Next, window, cx));
            })
            .capture_action(move |_: &Escape, window, cx| {
                cx.stop_propagation();
                let _ = escape.update(cx, |panel, cx| panel.cancel_editor(Then::Grid, window, cx));
            })
    }
}

//! How a cell looks: its text, marked while a change of it or of its row is pending, or
//! its editor.

use std::cell::Cell as Flag;
use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::input::{Enter, Escape, IndentInline, Input};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{ActiveTheme, IndexPath, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Editor, Field, Then};
use crate::grid::delegate::{GridDelegate, Source};
use crate::grid::rows::Place;

const LIST_WIDTH: Pixels = px(220.);
const LIST_HEIGHT: Pixels = px(240.);

impl GridDelegate {
    fn is_edited(&self, row: usize, column: usize) -> bool {
        matches!(&self.source, Source::Table(pages) if pages.edit(row as u64, column).is_some())
    }

    /// A cell: its text, marked while a change of it is pending, or its editor.
    pub(in crate::grid) fn render_cell(
        &self,
        row: usize,
        column: usize,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> AnyElement {
        let editor = self
            .editor
            .as_ref()
            .filter(|editor| (editor.cell.row, editor.cell.column) == (self.place(row), column));
        if let Some(editor) = editor {
            return editor.render(text, window, cx);
        }
        let theme = cx.theme();
        let (mark, color) = if matches!(self.place(row), Place::New(_)) {
            ("new", theme.success)
        } else if self.is_deleted(row) {
            ("deleted", theme.danger)
        } else if self.is_edited(row, column) {
            ("pending", theme.warning)
        } else {
            return text.into_any_element();
        };
        div()
            .id(SharedString::from(format!("{mark}-{row}-{column}")))
            .test_support()
            .size_full()
            .bg(color.opacity(0.3))
            .when(mark == "deleted", |cell| cell.line_through())
            .child(text)
            .into_any_element()
    }
}

impl Editor {
    fn render(&self, text: SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
        match &self.field {
            Field::Text(input) => self
                .keys(div().id("grid-editor"))
                .test_support()
                .size_full()
                .child(Input::new(input).xsmall().aria_label("Value"))
                .into_any_element(),
            Field::Labels(state, labels, placed) => {
                self.place(state, labels, placed, &text, window, cx);
                let panel = self.panel.clone();
                let outside = self.panel.clone();
                let items = labels.iter().map(|label| {
                    CommandItem::new()
                        .label(label.clone())
                        .checked(*label == text.as_ref())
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
                    .keys(div().id("grid-editor"))
                    .test_support()
                    .occlude()
                    .w(LIST_WIDTH)
                    .on_mouse_down_out(move |_, window, cx| {
                        let _ = outside.update(cx, |panel, cx| {
                            panel.cancel_editor(Then::Stay, window, cx);
                        });
                    })
                    .child(list);
                div()
                    .size_full()
                    .child(text)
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
        current: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if placed.replace(true) {
            return;
        }
        let Some(row) = labels.iter().position(|label| label == current) else {
            return;
        };
        let state = state.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| {
                state.set_selected_index(Some(IndexPath::default().row(row)), window, cx);
            });
        });
    }

    /// Enter and Tab commit, Escape cancels, ahead of what the field does with them.
    fn keys(&self, element: Stateful<Div>) -> Stateful<Div> {
        let [enter, tab, escape] = [(); 3].map(|()| self.panel.clone());
        element
            .capture_action(move |_: &Enter, window, cx| {
                cx.stop_propagation();
                let _ = enter.update(cx, |panel, cx| panel.commit_editor(Then::Grid, window, cx));
            })
            .capture_action(move |_: &IndentInline, window, cx| {
                cx.stop_propagation();
                let _ = tab.update(cx, |panel, cx| panel.commit_editor(Then::Next, window, cx));
            })
            .capture_action(move |_: &Escape, window, cx| {
                cx.stop_propagation();
                let _ = escape.update(cx, |panel, cx| panel.cancel_editor(Then::Grid, window, cx));
            })
    }
}

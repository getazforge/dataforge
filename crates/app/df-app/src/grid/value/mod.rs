//! The value panel: all of the selected cell's value beside the grid, a part at a time as
//! the user scrolls towards its end.

mod panel;
#[cfg(test)]
mod tests;

use df_core::value_panel::{HeldValue, Part, Reading};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::component::{ActiveTheme, Disableable, ElementExt, Selectable, h_flex, v_flex};
use gpui_kit::*;

use super::look::in_cell_font;
use super::shown::Shown;
use super::toolbar::label;
use crate::backend::{Backend, ValueAt};
use crate::icons::icon_button;
use crate::visible::visible;
pub(super) use panel::{ShowValue, bind_keys, value_entry};

/// A cell, and what the grid knows of its value.
struct Cell {
    /// Which opening of the grid it is of, its row and its column.
    at: (u64, usize, usize),
    column: SharedString,
    type_name: String,
    engine: Engine,
    shown: Shown,
    /// Where the core can read the value; `None` for one that is only here.
    stored: Option<(Backend, ValueAt)>,
}

/// The user put the panel away, or left it for the cells.
enum Leave {
    Close,
    ToCells,
}

pub(super) struct ValuePane {
    text: Entity<EditorState>,
    /// The width it opens with, which `sizes` then keeps.
    width: Pixels,
    sizes: Entity<ResizableState>,
    cell: Option<Cell>,
    /// The value as the grid has it.
    held: Option<HeldValue>,
    /// What was read of the value; `None` until its first part is.
    reading: Option<Reading>,
    /// The part on its way. Dropping it cancels the read.
    next: Option<Task<()>>,
    error: Option<SharedString>,
    raw: bool,
    wrap: bool,
}

impl EventEmitter<Leave> for ValuePane {}

impl ValuePane {
    fn new(width: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(false)
                .folding(false)
        });
        Self {
            text,
            width,
            sizes: cx.new(|_| ResizableState::default()),
            cell: None,
            held: None,
            reading: None,
            next: None,
            error: None,
            raw: false,
            wrap: true,
        }
    }

    /// Whether it is of that cell, showing the same value.
    fn is_of(&self, at: (u64, usize, usize), shown: &Shown) -> bool {
        let cell = self.cell.as_ref();
        cell.is_some_and(|cell| cell.at == at && cell.shown == *shown)
    }

    fn show(&mut self, cell: Option<Cell>, window: &mut Window, cx: &mut Context<Self>) {
        self.next = None;
        self.reading = None;
        self.error = None;
        self.held = None;
        self.cell = cell;
        self.text
            .update(cx, |text, cx| text.set_value("", window, cx));
        if let Some(cell) = &mut self.cell
            && let Shown::Value(value) = &cell.shown
        {
            let held = HeldValue::new(cell.engine, &cell.type_name, value.to_string());
            // Reading a short one again would only take longer.
            cell.stored.take_if(|_| !held.is_long());
            self.held = Some(held);
            self.read(window, cx);
        }
        cx.notify();
    }

    /// Reads the next part, unless one is on its way.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let whole = self.reading.as_ref().is_some_and(|r| !r.has_more());
        if whole || self.next.is_some() || self.error.is_some() {
            return;
        }
        let stored = self.cell.as_ref().and_then(|cell| cell.stored.clone());
        let Some((backend, at)) = stored else {
            if let Some(held) = &mut self.held {
                let part = held.next_part();
                self.add(part, window, cx);
            }
            return;
        };
        let first = self.reading.is_none();
        let answer = backend.read_value(first.then_some(at));
        self.next = Some(cx.spawn_in(window, async move |this, cx| {
            let part = answer.await;
            // The panel may have been closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.next = None;
                match (part, &mut this.cell) {
                    (Ok(part), _) => this.add(part, window, cx),
                    // The grid has the value too.
                    (Err(_), Some(cell)) if first => {
                        cell.stored = None;
                        this.read(window, cx);
                    }
                    (Err(error), _) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn add(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.reading {
            Some(reading) => {
                let more = reading.add(part);
                self.append(&more, window, cx);
            }
            None => {
                self.reading = Some(Reading::new(part, self.raw));
                self.write(window, cx);
            }
        }
        cx.notify();
    }

    /// Writes all that was read again.
    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        let text = legible(&reading.text());
        let wrap = self.wrap && !reading.is_hex();
        self.text.update(cx, |state, cx| {
            state.set_soft_wrap(wrap, window, cx);
            state.set_value(text, window, cx);
        });
    }

    /// Adds to the end, leaving the selection and the lines on screen where they are.
    fn append(&self, more: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |state, cx| {
            let (selected, reversed) = (state.selected_range(), state.is_selection_reversed());
            let scrolled = state.scroll_offset();
            let end = state.text().len();
            state.set_selected_range(end..end, cx);
            state.insert(legible(more), window, cx);
            state.set_selected_range_with_direction(selected, reversed, cx);
            state.set_scroll_offset(scrolled, cx);
        });
    }

    /// Reads on once the end of what was read comes near, as it was last drawn.
    fn read_near_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading.is_none() {
            return;
        }
        let text = self.text.read(cx);
        let end = text.text().len();
        // Without bounds the last line is not on screen.
        let near = text.range_to_bounds(&(end..end)).is_some_and(|last| {
            let screen = text.input_bounds();
            last.top() < screen.bottom() + screen.size.height
                && last.left() < screen.right() + screen.size.width
        });
        if near {
            self.read(window, cx);
        }
    }

    fn toggle_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.raw = !self.raw;
        if let Some(reading) = &mut self.reading {
            reading.set_raw(self.raw);
        }
        self.write(window, cx);
        cx.notify();
    }

    fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap = !self.wrap;
        self.text
            .update(cx, |text, cx| text.set_soft_wrap(self.wrap, window, cx));
        cx.notify();
    }

    /// Copies the whole value, as the grid copies its cell.
    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(Shown::Value(value)) = self.cell.as_ref().map(|cell| &cell.shown) {
            cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        }
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let reading = self.reading.as_ref();
        let size = match (reading, &self.next) {
            (Some(reading), _) => reading.label(),
            (None, Some(_)) => "Loading…".to_owned(),
            (None, None) => String::new(),
        };
        let name = self.cell.as_ref().map(|cell| cell.column.to_string());
        let format = reading.is_some_and(Reading::can_format).then(|| {
            icon_button("value-format", IconName::Braces, "Format")
                .selected(!self.raw)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_raw(window, cx)))
        });
        let wrap = reading.is_some_and(|reading| !reading.is_hex()).then(|| {
            icon_button("value-wrap", IconName::TextWrap, "Wrap")
                .selected(self.wrap)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_wrap(window, cx)))
        });
        h_flex()
            .flex_none()
            .gap_0p5()
            .px_2()
            .py_0p5()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(label("value-column", name.unwrap_or_default()).truncate())
            .child(
                label("value-size", size)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pl_1()
                    .text_color(cx.theme().muted_foreground),
            )
            .children(format)
            .children(wrap)
            .child(
                icon_button("value-copy", IconName::Copy, "Copy")
                    .disabled(self.held.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            )
            .child(
                icon_button("value-close", IconName::Close, "Close")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Leave::Close))),
            )
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.cell.as_ref().map(|cell| &cell.shown);
        if let Some(Shown::Word(word)) = shown {
            let word = label("value-word", word.to_string())
                .p_2()
                .text_color(cx.theme().muted_foreground);
            return in_cell_font(word, cx).into_any_element();
        }
        let pane = cx.weak_entity();
        let editor = Editor::new(&self.text)
            .readonly(true)
            .bordered(false)
            .aria_label("Value")
            .size_full();
        in_cell_font(div(), cx)
            .flex_1()
            .min_h_0()
            .child(editor)
            // After the text, whose place in this frame it asks for.
            .on_prepaint(move |_, window, cx| {
                let pane = pane.clone();
                window.defer(cx, move |window, cx| {
                    // The panel may have been closed.
                    let _ = pane.update(cx, |pane, cx| pane.read_near_end(window, cx));
                });
            })
            .into_any_element()
    }
}

/// `text` as it is safe to read, with the line breaks of any system.
fn legible(text: &str) -> String {
    visible(&text.replace("\r\n", "\n")).into_owned()
}

impl Focusable for ValuePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Render for ValuePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let error = self.error.clone().map(|error| {
            label("value-error", error.to_string())
                .flex_none()
                .px_2()
                .py_1()
                .text_sm()
                .text_color(danger)
                .bg(danger.opacity(0.1))
        });
        v_flex()
            .id("value-pane")
            .test_support()
            .key_context(panel::CONTEXT)
            .on_action(cx.listener(|_, _: &ShowValue, _, cx| cx.emit(Leave::Close)))
            .on_action(cx.listener(|_, _: &panel::ToCells, _, cx| cx.emit(Leave::ToCells)))
            .on_action(|_: &panel::ToNext, window, cx| window.focus_next(cx))
            .on_action(|_: &panel::ToPrevious, window, cx| window.focus_prev(cx))
            .size_full()
            .child(self.bar(cx))
            .children(error)
            .child(self.body(cx))
    }
}

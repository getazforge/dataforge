//! Editing a field of a hash in place. Enter saves it on the server at once.

use df_core::keys;
use df_driver_api::{HashFieldEdit, KeyContent, KeyValue};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    Editor as TextEditor, EditorState, Enter, Escape, Input, InputState,
};
use gpui_kit::component::{ActiveTheme, Sizable, v_flex};
use gpui_kit::*;

use super::KeyViewer;

actions!(key_viewer, [EditValue]);

/// The key context of the element around the table.
pub(super) const CONTEXT: &str = "KeyValues";

/// The column of a hash that holds the values.
const VALUE_COLUMN: usize = 1;

const POPUP_WIDTH: Pixels = px(480.);
const POPUP_HEIGHT: Pixels = px(200.);

/// Every viewer asks for the keys, and the first one binds them.
pub(super) fn bind_keys(cx: &mut App) {
    let bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&EditValue)
        .next()
        .is_some();
    if !bound {
        cx.bind_keys(["enter", "f2"].map(|key| KeyBinding::new(key, EditValue, Some(CONTEXT))));
    }
}

enum Field {
    Line(Entity<InputState>),
    /// For a value a one-line input would take the breaks and tabs out of.
    Lines(Entity<EditorState>),
}

impl Field {
    fn text(&self, cx: &App) -> String {
        match self {
            Self::Line(input) => input.read(cx).value().to_string(),
            Self::Lines(input) => input.read(cx).value().to_string(),
        }
    }
}

/// The open editor of one value.
pub(super) struct Editor {
    row: usize,
    field: Field,
    viewer: WeakEntity<KeyViewer>,
}

impl Editor {
    pub fn is_at(&self, row: usize, column: usize) -> bool {
        (self.row, VALUE_COLUMN) == (row, column)
    }

    #[cfg(test)]
    pub fn text(&self, cx: &App) -> String {
        self.field.text(cx)
    }

    pub fn render(&self, cx: &App) -> AnyElement {
        match &self.field {
            Field::Line(input) => self
                .keys(div().id("key-editor"), false)
                .test_support()
                .size_full()
                .child(Input::new(input).xsmall().aria_label("Value"))
                .into_any_element(),
            Field::Lines(input) => {
                let viewer = self.viewer.clone();
                let save = Button::new("key-save")
                    .label("Save")
                    .primary()
                    .small()
                    .on_click(move |_, window, cx| {
                        // The viewer is gone only with its window.
                        let _ = viewer.update(cx, |viewer, cx| viewer.save(window, cx));
                    });
                let popup = self
                    .keys(v_flex().id("key-editor"), true)
                    .test_support()
                    .occlude()
                    .w(POPUP_WIDTH)
                    .h(POPUP_HEIGHT)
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
                    .child(div().flex().justify_end().child(save));
                div()
                    .size_full()
                    .child(deferred(anchored().snap_to_window().child(popup)).with_priority(1))
                    .into_any_element()
            }
        }
    }

    /// Enter saves and Escape cancels, ahead of what the field does with them. Where
    /// Enter breaks a line, it saves with Ctrl or Cmd.
    fn keys(&self, element: Stateful<Div>, breaks_lines: bool) -> Stateful<Div> {
        let [enter, escape] = [(); 2].map(|()| self.viewer.clone());
        element
            .capture_action(move |action: &Enter, window, cx| {
                if breaks_lines && !action.secondary {
                    return;
                }
                cx.stop_propagation();
                let _ = enter.update(cx, |viewer, cx| viewer.save(window, cx));
            })
            .capture_action(move |_: &Escape, window, cx| {
                cx.stop_propagation();
                let _ = escape.update(cx, |viewer, cx| viewer.cancel(window, cx));
            })
    }
}

impl KeyViewer {
    /// Opens the editor of a hash's value, when all of it and of its field is text.
    pub(super) fn open_editor(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let busy = self.loading || self.saving || self.table.read(cx).delegate().editor.is_some();
        if busy || column != VALUE_COLUMN {
            return;
        }
        let Some((field, value)) = self.field_at(row) else {
            return;
        };
        let (true, Ok(old)) = (keys::editable(field), std::str::from_utf8(value)) else {
            return;
        };
        let old = old.to_owned();
        let field = field_of(&old, window, cx);
        self.error = None;
        cx.notify();
        // Saving what the field made of it would change more than what was typed.
        if field.text(cx) != old {
            self.error = Some("This value can only be edited in a console".into());
            return;
        }
        let editor = Editor {
            row,
            field,
            viewer: cx.weak_entity(),
        };
        self.table.update(cx, |table, cx| {
            table.delegate_mut().editor = Some(editor);
            cx.notify();
        });
    }

    fn field_at(&self, row: usize) -> Option<&(Vec<u8>, Vec<u8>)> {
        match &self.value {
            Some(KeyValue {
                content: KeyContent::Hash(fields),
                ..
            }) => fields.get(row),
            _ => None,
        }
    }

    /// Sends what the editor holds, if it changes the value. The editor stays until the
    /// server has it.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let editor = self.table.read(cx).delegate().editor.as_ref();
        let Some((row, typed)) = editor.map(|editor| (editor.row, editor.field.text(cx))) else {
            return;
        };
        let (Some(at), Some((field, old))) = (self.at.clone(), self.field_at(row).cloned()) else {
            return;
        };
        if typed.as_bytes() == old {
            self.cancel(window, cx);
            return;
        }
        let edit = HashFieldEdit {
            field,
            old,
            new: typed.into_bytes(),
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let generation = self.generation;
        let answer = self.backend.edit_field(at, edit);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // The viewer is gone only with its window.
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.saving = false;
                match answer {
                    Ok(value) => {
                        this.show(Some(value), cx);
                        this.table.focus_handle(cx).focus(window, cx);
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What was sent cannot be taken back; its answer closes the editor.
        if self.saving {
            return;
        }
        self.error = None;
        self.close_editor(cx);
        self.table.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_editor(&self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.delegate_mut().editor = None;
            cx.notify();
        });
    }
}

/// A focused field that holds `text`.
fn field_of(text: &str, window: &mut Window, cx: &mut Context<KeyViewer>) -> Field {
    let text = text.to_owned();
    if text.contains(['\n', '\r', '\t']) {
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(false)
                .folding(false)
                .default_value(text)
        });
        input.focus_handle(cx).focus(window, cx);
        return Field::Lines(input);
    }
    let input = cx.new(|cx| InputState::new(window, cx));
    input.update(cx, |input, cx| {
        input.set_value(text, window, cx);
        input.select_all(window, cx);
        input.focus(window, cx);
    });
    Field::Line(input)
}

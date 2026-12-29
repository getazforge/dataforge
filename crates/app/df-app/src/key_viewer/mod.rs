//! One key of a key-value data source: what it holds, by its type. A field of a hash can
//! be edited; everything else is read-only.

mod editor;
mod table;
#[cfg(test)]
mod tests;

use std::time::Duration;

use df_core::keys;
use df_driver_api::{KeyContent, KeyKind, KeyValue};
use df_sql::command_line;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor as TextEditor, EditorState};
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, KeyAt};
use crate::icons::icon_button;
use editor::EditValue;
use table::ValueTable;

pub struct KeyViewer {
    backend: Backend,
    at: Option<KeyAt>,
    /// `None` while it is read, and when it cannot be.
    value: Option<KeyValue>,
    /// The text of a string on screen, made when it is first drawn.
    text: Option<Entity<EditorState>>,
    table: Entity<TableState<ValueTable>>,
    error: Option<SharedString>,
    /// Bumped by each read, so answers for an older one are dropped.
    generation: u64,
    loading: bool,
    saving: bool,
    _table_events: Subscription,
}

impl KeyViewer {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        editor::bind_keys(cx);
        let table = cx.new(|cx| {
            TableState::new(ValueTable::default(), window, cx)
                .sortable(false)
                .col_selectable(false)
                .cell_selectable(true)
        });
        let table_events = cx.subscribe_in(&table, window, |this, _, event, window, cx| {
            if let TableEvent::DoubleClickedCell(row, column) = event {
                this.open_editor(*row, *column, window, cx);
            }
        });
        Self {
            backend,
            at: None,
            value: None,
            text: None,
            table,
            error: None,
            generation: 0,
            loading: false,
            saving: false,
            _table_events: table_events,
        }
    }

    /// The key as text, once one was opened.
    pub fn key_name(&self) -> Option<SharedString> {
        let at = self.at.as_ref()?;
        Some(command_line::shown(&at.key).into_owned().into())
    }

    /// The source of the key.
    pub fn source(&self) -> &Backend {
        &self.backend
    }

    pub fn open(&mut self, source: Backend, at: KeyAt, cx: &mut Context<Self>) {
        self.backend = source;
        self.at = Some(at);
        self.show(None, cx);
        self.table.update(cx, |table, cx| {
            table.clear_selection(cx);
            table.scroll_to_row(0, cx);
        });
        self.read(cx);
    }

    /// The session the key was read on ended: it has to be read again.
    pub fn disconnected(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.loading = false;
        self.saving = false;
        self.close_editor(cx);
        self.show(None, cx);
        self.error = Some("Disconnected".into());
    }

    /// Reads the key, leaving what is shown of it until the answer.
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.at.clone() else {
            return;
        };
        self.generation += 1;
        self.loading = true;
        self.saving = false;
        self.error = None;
        self.close_editor(cx);
        cx.notify();
        let generation = self.generation;
        let answer = self.backend.open_key(at);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The viewer is gone only with its window.
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match answer {
                    Ok(value) => this.show(Some(value), cx),
                    Err(error) => {
                        this.show(None, cx);
                        this.error = Some(error.into());
                    }
                }
            });
        })
        .detach();
    }

    fn show(&mut self, value: Option<KeyValue>, cx: &mut Context<Self>) {
        let rows = value.as_ref().map(keys::rows).unwrap_or_default();
        self.table.update(cx, |table, cx| {
            *table.delegate_mut() = ValueTable::new(rows);
            table.refresh(cx);
        });
        self.value = value;
        self.text = None;
        self.error = None;
        cx.notify();
    }

    fn header(&self, value: &KeyValue, cx: &App) -> impl IntoElement + use<> {
        let kind = kind(&value.content).to_string();
        let expiry = value.expires_in.map(expires_in);
        let more = value.has_more.then(|| "more on the server".to_owned());
        h_flex()
            .gap_3()
            .child(note("key-type", kind))
            .children(expiry.map(|expiry| note("key-expiry", expiry)))
            .children(
                more.map(|more| note("key-more", more).text_color(cx.theme().muted_foreground)),
            )
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self.key_name().unwrap_or_default();
        h_flex()
            .flex_none()
            .gap_3()
            .px_2()
            .py_0p5()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                icon_button("reload-key", IconName::RefreshCw, "Refresh")
                    .disabled(self.at.is_none() || self.loading || self.saving)
                    .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(name),
            )
            .children(self.value.as_ref().map(|value| self.header(value, cx)))
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.value.as_ref()?.content {
            KeyContent::Other(_) => None,
            KeyContent::String(text) => {
                let state = self.text.get_or_insert_with(|| {
                    let text = command_line::shown(text).into_owned();
                    cx.new(|cx| {
                        EditorState::new(window, cx)
                            .language("text")
                            .line_number(false)
                            .folding(false)
                            .default_value(text)
                    })
                });
                let text = TextEditor::new(state)
                    .readonly(true)
                    .bordered(false)
                    .aria_label("Value")
                    .size_full();
                Some(
                    div()
                        .size_full()
                        .text_sm()
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(text)
                        .into_any_element(),
                )
            }
            _ => Some(
                div()
                    .key_context(editor::CONTEXT)
                    .on_action(cx.listener(|this, _: &EditValue, window, cx| {
                        let selected = this.table.read(cx).selected_cell();
                        if let Some((row, column)) = selected {
                            this.open_editor(row, column, window, cx);
                        }
                    }))
                    .size_full()
                    .child(DataTable::new(&self.table).xsmall().bordered(false))
                    .into_any_element(),
            ),
        }
    }
}

impl Render for KeyViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|error| {
            note("key-error", error)
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().danger)
        });
        v_flex()
            .size_full()
            .child(self.toolbar(cx))
            .children(error)
            .child(div().flex_1().min_h_0().children(self.body(window, cx)))
    }
}

fn note(
    id: &'static str,
    text: impl Into<SharedString>,
) -> impl IntoElement + Styled + ParentElement {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

fn kind(content: &KeyContent) -> KeyKind {
    match content {
        KeyContent::String(_) => KeyKind::String,
        KeyContent::Hash(_) => KeyKind::Hash,
        KeyContent::List(_) => KeyKind::List,
        KeyContent::Set(_) => KeyKind::Set,
        KeyContent::SortedSet(_) => KeyKind::SortedSet,
        KeyContent::Stream(_) => KeyKind::Stream,
        KeyContent::Other(name) => KeyKind::Other(name.clone()),
    }
}

/// In the largest unit it has one of, as it was when the key was read.
fn expires_in(left: Duration) -> String {
    let seconds = left.as_secs();
    let (count, unit) = match seconds {
        0..60 => (seconds, "s"),
        60..3_600 => (seconds / 60, "min"),
        3_600..86_400 => (seconds / 3_600, "h"),
        _ => (seconds / 86_400, "d"),
    };
    format!("expires in {count} {unit}")
}

//! The fields that name a table of any data source: the source, the schema and the name.

use df_core::transfer::TableId;
use df_driver_api::Engine;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use super::TableAt;
use crate::backend::{Backend, Sources};
use crate::dialog::message;

pub(super) struct TablePicker {
    sources: Entity<Sources>,
    source: Backend,
    /// Of the source chosen, once it has answered.
    schemas: Vec<String>,
    schema: Option<String>,
    pub(super) name: Entity<InputState>,
    error: Option<SharedString>,
    loading: Option<Task<()>>,
    _name_events: Subscription,
}

impl TablePicker {
    /// Starts at `at`.
    pub fn new(
        sources: Entity<Sources>,
        at: &TableAt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = at.table.table.clone();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let name_events = cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut picker = Self {
            sources,
            source: at.source.clone(),
            schemas: Vec::new(),
            schema: Some(at.table.schema.clone()),
            name,
            error: None,
            loading: None,
            _name_events: name_events,
        };
        picker.load(cx);
        picker
    }

    /// `None` until a schema and a name are there.
    pub fn chosen(&self, cx: &App) -> Option<TableAt> {
        let name = self.name.read(cx).value();
        let name = name.trim();
        // Until the source answers, the schema kept may be another source's.
        let listed = |schema: &String| self.schemas.contains(schema) && !name.is_empty();
        let schema = self.schema.clone().filter(listed)?;
        Some(TableAt {
            source: self.source.clone(),
            table: TableId {
                schema,
                table: name.to_owned(),
            },
        })
    }

    pub fn choose_source(&mut self, source: Backend, cx: &mut Context<Self>) {
        self.source = source;
        self.schemas.clear();
        self.load(cx);
        cx.notify();
    }

    pub fn choose_schema(&mut self, schema: String, cx: &mut Context<Self>) {
        self.schema = Some(schema);
        cx.notify();
    }

    /// Keeps the schema when the source has it, and takes its first otherwise.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let schemas = self.source.schemas();
        self.loading = Some(cx.spawn(async move |this, cx| {
            let answer = schemas.await;
            // The picker goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(schemas) => {
                        let kept = this.schema.take().filter(|s| schemas.contains(s));
                        this.schema = kept.or_else(|| schemas.first().cloned());
                        this.schemas = schemas;
                    }
                    Err(error) => {
                        this.schema = None;
                        this.error = Some(error.into());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn source_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sources: Vec<Backend> = self
            .sources
            .read(cx)
            .iter()
            .filter(|source| !matches!(source.engine(), Engine::MongoDb | Engine::Redis))
            .cloned()
            .collect();
        let picker = cx.entity();
        Button::new("target-source")
            .label(self.source.source_name())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                sources.iter().fold(menu.scrollable(true), |menu, source| {
                    let (picker, source) = (picker.clone(), source.clone());
                    let item = PopupMenuItem::new(source.source_name());
                    menu.item(item.on_click(move |_, _, cx| {
                        picker.update(cx, |picker, cx| picker.choose_source(source.clone(), cx));
                    }))
                })
            })
    }

    fn schema_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let schemas = self.schemas.clone();
        let picker = cx.entity();
        Button::new("target-schema")
            .label(self.schema.clone().unwrap_or_else(|| "Schema".to_owned()))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                schemas.iter().fold(menu.scrollable(true), |menu, schema| {
                    let (picker, schema) = (picker.clone(), schema.clone());
                    let item = PopupMenuItem::new(schema.clone());
                    menu.item(item.on_click(move |_, _, cx| {
                        picker.update(cx, |picker, cx| picker.choose_schema(schema.clone(), cx));
                    }))
                })
            })
    }
}

impl Render for TablePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(self.source_menu(cx))
                    .child(self.schema_menu(cx))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.name).aria_label("Table")),
                    ),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| message("target-error", error, danger)),
            )
    }
}

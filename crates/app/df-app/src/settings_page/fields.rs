//! The control each setting is changed with, by its kind.

use std::collections::BTreeMap;

use df_core::Settings;
use df_core::settings::{Kind, Setting, settings};
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme, IndexPath, Sizable, h_flex};
use gpui_kit::*;
use serde_json::Value;

use super::SettingsPanel;
use crate::form_layout::{check_row, line, row};
use crate::icons::icon_button;
use crate::preferences;

const NUMBER_WIDTH: Pixels = px(96.);
const TEXT_WIDTH: Pixels = px(240.);
/// Stands for an empty font name.
const DEFAULT_FONT: &str = "Default";

type FontChoice = Entity<SelectState<SearchableVec<SharedString>>>;

/// What holds the text being typed, by the key of its setting.
pub(super) struct Fields {
    inputs: BTreeMap<&'static str, Entity<InputState>>,
    fonts: BTreeMap<&'static str, FontChoice>,
    _events: Vec<Subscription>,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPanel>) -> Self {
        let mut fields = Self {
            inputs: BTreeMap::new(),
            fonts: BTreeMap::new(),
            _events: Vec::new(),
        };
        for setting in settings() {
            match setting.kind {
                Kind::Number(..) | Kind::Text => fields.add_input(setting, window, cx),
                Kind::Font => fields.add_font(setting, window, cx),
                Kind::Toggle | Kind::Choice(_) | Kind::CsvFormats | Kind::Shortcuts => {}
            }
        }
        fields
    }

    fn add_input(
        &mut self,
        setting: &'static Setting,
        window: &mut Window,
        cx: &mut Context<SettingsPanel>,
    ) {
        let text = text_of(setting.key, preferences::get(cx));
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let events = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    let text = input.read(cx).value();
                    this.typed(setting, &text, cx);
                }
                // What was not taken does not stay as if it were.
                InputEvent::Blur if this.error_of(setting.key).is_some() => {
                    this.error = None;
                    this.show_value(setting, window, cx);
                }
                _ => {}
            }
        });
        self.inputs.insert(setting.key, input);
        self._events.push(events);
    }

    fn add_font(
        &mut self,
        setting: &'static Setting,
        window: &mut Window,
        cx: &mut Context<SettingsPanel>,
    ) {
        let current = text_of(setting.key, preferences::get(cx));
        let mut names = cx.text_system().all_font_names();
        // One named in the file that is not installed is shown all the same.
        names.push(current.clone());
        // The system's own aliases start with a point.
        names.retain(|name| !name.is_empty() && !name.starts_with('.'));
        names.sort_unstable();
        names.dedup();
        let selected = names.iter().position(|name| *name == current);
        let names: Vec<SharedString> = std::iter::once(DEFAULT_FONT.into())
            .chain(names.into_iter().map(SharedString::from))
            .collect();
        let selected = IndexPath::new(selected.map_or(0, |position| position + 1));
        let choice = cx.new(|cx| {
            SelectState::new(SearchableVec::new(names), Some(selected), window, cx).searchable(true)
        });
        let events = cx.subscribe(&choice, |this, _, event, cx| {
            let SelectEvent::Confirm(name) = event;
            let name = name.as_ref().filter(|name| *name != DEFAULT_FONT);
            this.change(
                setting.key,
                name.map(ToString::to_string).unwrap_or_default(),
                cx,
            );
        });
        self.fonts.insert(setting.key, choice);
        self._events.push(events);
    }
}

/// The value of a setting as it is typed.
fn text_of(key: &str, settings: &Settings) -> String {
    match settings.value(key) {
        Some(Value::String(text)) => text,
        Some(value) => value.to_string(),
        None => String::new(),
    }
}

impl SettingsPanel {
    fn typed(&mut self, setting: &'static Setting, text: &str, cx: &mut Context<Self>) {
        match (setting.kind, text.trim().parse::<u32>()) {
            (Kind::Number(..), Ok(number)) => self.change(setting.key, number, cx),
            // Not a number at all, which the setting refuses with its range.
            _ => self.change(setting.key, text, cx),
        }
    }

    pub(super) fn error_of(&self, key: &str) -> Option<&SharedString> {
        let (of, error) = self.error.as_ref()?;
        (*of == key).then_some(error)
    }

    /// Puts what the setting holds into its field.
    fn show_value(&mut self, setting: &Setting, window: &mut Window, cx: &mut Context<Self>) {
        let text = text_of(setting.key, preferences::get(cx));
        if let Some(input) = self.fields.inputs.get(setting.key) {
            input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        }
        if let Some(choice) = self.fields.fonts.get(setting.key) {
            let name = match text.is_empty() {
                true => DEFAULT_FONT.into(),
                false => SharedString::from(text),
            };
            choice.update(cx, |choice, cx| {
                choice.set_selected_value(&name, window, cx);
            });
        }
        cx.notify();
    }

    fn reset(&mut self, setting: &'static Setting, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(default) = Settings::default().value(setting.key) {
            self.change(setting.key, default, cx);
            self.show_value(setting, window, cx);
        }
    }

    /// The setting's control, a button back to its default once it has another value, and
    /// why the last change to it was refused.
    pub(super) fn field(&self, setting: &'static Setting, cx: &mut Context<Self>) -> AnyElement {
        let key = setting.key;
        let value = preferences::get(cx).value(key);
        let changed = value != Settings::default().value(key);
        let field = match setting.kind {
            Kind::Toggle => check_row(
                Checkbox::new(key)
                    .label(setting.label)
                    .checked(value == Some(Value::Bool(true)))
                    .on_click(cx.listener(move |this, &on: &bool, _, cx| {
                        this.change(key, on, cx);
                    })),
            ),
            Kind::Choice(choices) => {
                let radios = choices.iter().map(|&(name, label)| {
                    Radio::new(SharedString::from(format!("{key}-{name}")))
                        .label(label)
                        .checked(value.as_ref().is_some_and(|value| value == name))
                        .on_change(cx.listener(move |this, _, _, cx| {
                            this.change(key, name, cx);
                        }))
                });
                row(setting.label).child(h_flex().gap_4().children(radios))
            }
            Kind::Number(..) | Kind::Text => {
                let width = match setting.kind {
                    Kind::Text => TEXT_WIDTH,
                    _ => NUMBER_WIDTH,
                };
                let input = self.fields.inputs.get(key).map(|input| {
                    let input = Input::new(input).small().aria_label(setting.label);
                    div().id(key).test_support().w(width).child(input)
                });
                row(setting.label).children(input)
            }
            Kind::Font => {
                let choice = self.fields.fonts.get(key).map(|choice| {
                    let choice = Select::new(choice)
                        .id(key)
                        .small()
                        .accessibility_label(setting.label);
                    div().w(TEXT_WIDTH).child(choice)
                });
                row(setting.label).children(choice)
            }
            // A page of its own.
            Kind::CsvFormats | Kind::Shortcuts => return div().into_any_element(),
        };
        let reset = changed.then(|| {
            icon_button(
                SharedString::from(format!("reset-{key}")),
                IconName::Undo2,
                "Reset",
            )
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.reset(setting, window, cx)))
        });
        let error = self.error_of(key).cloned();
        let error = error.map(|error| line("settings-error", error).text_color(cx.theme().danger));
        h_flex()
            .gap_2()
            .child(field)
            .children(reset)
            .children(error)
            .into_any_element()
    }
}

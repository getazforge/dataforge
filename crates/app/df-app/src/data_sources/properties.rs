//! The settings a data source gives its driver, as a table of names and values. One the
//! driver refuses is told apart as it is typed, and keeps the changes from being applied.

use df_core::connection::SavedProfile;
use df_core::driver_properties;
use df_driver_api::property::{Properties, refusal};
use df_driver_api::{ConnectionConfig, Engine};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::DataSourcesPanel;
use super::choices::Section;
use crate::icons::icon_button;
use crate::popup::after_menu;

const NAME_WIDTH: Pixels = px(240.);
/// The column of what a property is for.
const ABOUT_WIDTH: Pixels = px(16.);

pub(super) struct Row {
    name: Entity<InputState>,
    value: Entity<InputState>,
    _typed: [Subscription; 2],
}

impl Row {
    fn new(
        name: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<DataSourcesPanel>,
    ) -> Self {
        let input = |text: &str, window: &mut Window, cx: &mut Context<DataSourcesPanel>| {
            let text = text.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let (name, value) = (input(name, window, cx), input(value, window, cx));
        let typed = [&name, &value].map(|input| {
            cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.take_properties(cx);
                }
            })
        });
        Self {
            name,
            value,
            _typed: typed,
        }
    }

    fn texts(&self, cx: &App) -> (String, String) {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        (text(&self.name), text(&self.value))
    }
}

/// Whether nothing was typed in the row yet, which is then no property.
fn is_blank((name, value): &(String, String)) -> bool {
    name.is_empty() && value.is_empty()
}

impl DataSourcesPanel {
    pub(super) fn show_properties(
        &mut self,
        config: Option<&ConnectionConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let given = config.map_or(&[][..], |config| &config.properties);
        self.properties = given
            .iter()
            .map(|(name, value)| Row::new(name, value, window, cx))
            .collect();
    }

    /// Puts what the rows hold into the data source shown.
    fn take_properties(&mut self, cx: &mut Context<Self>) {
        let mut given: Vec<_> = self.properties.iter().map(|row| row.texts(cx)).collect();
        given.retain(|property| !is_blank(property));
        self.edit(|saved| saved.profile.config.properties = given);
        cx.notify();
    }

    /// Adds a row for the property `name`, or an empty one, and waits for the rest of it.
    pub(super) fn add_property(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let row = Row::new(name, "", window, cx);
        let next = if name.is_empty() {
            &row.name
        } else {
            &row.value
        };
        next.focus_handle(cx).focus(window, cx);
        self.properties.push(row);
        self.take_properties(cx);
    }

    fn remove_property(&mut self, index: usize, cx: &mut Context<Self>) {
        self.properties.remove(index);
        self.take_properties(cx);
    }

    /// The first data source with a property its driver refuses, and why.
    pub(super) fn refused_property(&self) -> Option<SharedString> {
        let session = self.session.as_ref().ok()?;
        session.editor.sources().find_map(|(id, saved)| {
            let config = &saved.profile.config;
            let known = driver_properties(config.engine);
            let refused = Properties::check(known, &config.properties).err()?;
            let in_sight = Some(id) == self.selected && self.section == Section::Properties;
            Some(if in_sight {
                // Its row says why.
                SharedString::default()
            } else {
                format!("{}: {}", config.name, refused.message).into()
            })
        })
    }

    pub(super) fn properties(&self, saved: &SavedProfile, cx: &mut Context<Self>) -> Vec<Div> {
        let engine = saved.profile.config.engine;
        let given: Vec<_> = self.properties.iter().map(|row| row.texts(cx)).collect();
        let mut rows: Vec<_> = (0..given.len())
            .map(|index| self.property(engine, &given, index, cx))
            .collect();
        rows.push(h_flex().child(self.add_menu(engine, &given, cx)));
        rows
    }

    fn property(
        &self,
        engine: Engine,
        given: &[(String, String)],
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = &self.properties[index];
        let known = driver_properties(engine);
        let about = known
            .iter()
            .find(|property| property.name == given[index].0)
            .map(|property| {
                div()
                    .id(("property-about", index))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(property.description)
                    .child(Icon::new(IconName::Info).small())
                    .tooltip(|window, cx| Tooltip::new(property.description).build(window, cx))
            });
        let refused = refusal(known, given, index)
            .filter(|_| !is_blank(&given[index]))
            .map(|refused| {
                div()
                    .id(("property-error", index))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(refused.message.clone())
                    .text_color(cx.theme().danger)
                    .child(refused.message)
            });
        let input = |id, label, state| {
            div()
                .id((id, index))
                .test_support()
                .child(Input::new(state).small().aria_label(label))
        };
        let remove = icon_button(("property-remove", index), IconName::Minus, "Remove")
            .on_click(cx.listener(move |this, _, _, cx| this.remove_property(index, cx)));
        let fields = h_flex()
            .gap_2()
            .child(input("property-name", "Name", &row.name).w(NAME_WIDTH))
            .child(
                input("property-value", "Value", &row.value)
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                div()
                    .w(ABOUT_WIDTH)
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .children(about),
            )
            .child(remove);
        v_flex().gap_1().child(fields).children(refused)
    }

    /// The properties not given yet, and an empty row for any other.
    fn add_menu(
        &self,
        engine: Engine,
        given: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut names: Vec<_> = driver_properties(engine)
            .iter()
            .map(|property| property.name)
            .collect();
        names.retain(|name| !given.iter().any(|(given, _)| given == name));
        let this = cx.weak_entity();
        icon_button("property-add", IconName::Plus, "Add property").dropdown_menu(
            move |menu, _, _| {
                let item = |title: &'static str, name: &'static str| {
                    let this = this.clone();
                    PopupMenuItem::new(title).on_click(move |_, window, cx| {
                        let this = this.clone();
                        after_menu(window, cx, move |window, cx| {
                            // The window may be closed by then.
                            let _ = this.update(cx, |this, cx| this.add_property(name, window, cx));
                        });
                    })
                };
                let menu = names
                    .iter()
                    .fold(menu, |menu, name| menu.item(item(name, name)));
                menu.item(item("Other", ""))
            },
        )
    }
}

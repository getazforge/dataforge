//! How the tab looks: the list on the left, the form or the engine picker on the
//! right.

use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::input::Input;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::form::Field;
use super::{CloseRequested, DataSourcesPanel};
use crate::editor_area::{TabTitle, tab_list};
use crate::icons::engine_badge;

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "DataSourcesPanel";

const LIST_WIDTH: Pixels = px(240.);
const LABEL_WIDTH: Pixels = px(90.);
const FORM_WIDTH: Pixels = px(480.);

/// A line of text that tests can read.
fn line(id: &'static str, text: SharedString) -> impl IntoElement + Styled {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

impl DataSourcesPanel {
    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editable = self.session.is_ok();
        let selected = self.selected.is_some();
        let actions = h_flex()
            .gap_1()
            .p_1()
            .child(
                Button::new("source-add")
                    .small()
                    .label("Add")
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(
                Button::new("source-duplicate")
                    .ghost()
                    .small()
                    .label("Duplicate")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
            )
            .child(
                Button::new("source-delete")
                    .ghost()
                    .small()
                    .label("Delete")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            );
        let rows: Vec<_> = self
            .session
            .iter()
            .flat_map(|session| session.editor.sources())
            .enumerate()
            .map(|(row, (id, saved))| {
                let name = SharedString::from(saved.profile.config.name.clone());
                div()
                    .id(("data-source", row))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(name.clone())
                    .child(
                        ListItem::new(("data-source-item", row))
                            .selected(self.selected == Some(id))
                            .text_sm()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(engine_badge(saved.profile.config.engine, cx))
                                    .child(name),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select(Some(id), window, cx);
                            })),
                    )
            })
            .collect();
        v_flex()
            .w(LIST_WIDTH)
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(actions)
            .child(
                v_flex()
                    .id("data-source-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    fn form(&self, engine: Engine, cx: &App) -> impl IntoElement {
        let row = |label: SharedString| {
            h_flex()
                .gap_2()
                .child(div().w(LABEL_WIDTH).flex_none().child(label))
        };
        let fields = Field::ALL.into_iter().filter_map(|field| {
            let label = field.label(engine)?;
            let input = Input::new(self.inputs.get(field)).aria_label(label);
            let error = (field == Field::Name)
                .then(|| self.name_error.clone())
                .flatten();
            Some(
                v_flex()
                    .gap_1()
                    .child(
                        row(label.into())
                            .child(div().id(field.id()).test_support().flex_1().child(input)),
                    )
                    .children(error.map(|error| {
                        row(SharedString::default())
                            .child(line("source-name-error", error).text_color(cx.theme().danger))
                    })),
            )
        });
        v_flex()
            .gap_2()
            .text_sm()
            .child(row("Engine".into()).child(line("source-engine", engine.to_string().into())))
            .children(fields)
    }

    /// The picker while adding, or else the form of the selected data source.
    fn detail(&self, cx: &App) -> Option<AnyElement> {
        if let Some((picker, _)) = &self.picker {
            return Some(picker.clone().into_any_element());
        }
        let saved = self.session.as_ref().ok()?.editor.get(self.selected?)?;
        Some(
            self.form(saved.profile.config.engine, cx)
                .into_any_element(),
        )
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let failure = self
            .session
            .as_ref()
            .err()
            .or(self.apply_error.as_ref())
            .cloned();
        h_flex()
            .gap_2()
            .p_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().children(
                failure.map(|text| line("source-error", text).text_color(cx.theme().danger)),
            ))
            .child(
                Button::new("source-revert")
                    .label("Revert")
                    .disabled(!self.has_unsaved_changes() && self.name_error.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .child(
                Button::new("source-apply")
                    .primary()
                    .label("Apply")
                    .disabled(!self.can_apply())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apply(window, cx);
                    })),
            )
    }
}

impl EventEmitter<PanelEvent> for DataSourcesPanel {}

impl EventEmitter<CloseRequested> for DataSourcesPanel {}

impl Focusable for DataSourcesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for DataSourcesPanel {
    fn panel_name(&self) -> &'static str {
        PANEL_NAME
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.shown = active;
        cx.notify();
    }

    fn dump(&self, _: &App) -> PanelState {
        PanelState::new(PANEL_NAME)
    }
}

impl Panel for DataSourcesPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = TabTitle {
            icon: Icon::new(IconName::Database).small().into_any_element(),
            name: "Data sources".into(),
            source: None,
            shown: self.shown,
        };
        title.render(
            "close-data-sources".into(),
            |cx| cx.emit(CloseRequested),
            cx,
        )
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}

impl Render for DataSourcesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("data-sources")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.list(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(FORM_WIDTH)
                            .p_3()
                            .children(self.detail(cx)),
                    ),
            )
            .child(self.footer(cx))
    }
}

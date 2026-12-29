//! How the tab looks: the list on the left, the form (see `sections`) or the engine
//! picker on the right, over the buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::connection_test::Test;
use super::{CloseRequested, DataSourcesPanel};
use crate::editor_area::{TabTitle, tab_list};
use crate::engine_icon::engine_icon;
use crate::form_layout::{line, list_pane, list_row};
use crate::icons::icon_button;

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "DataSourcesPanel";

const PICKER_WIDTH: Pixels = px(360.);

impl DataSourcesPanel {
    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.selected.is_some();
        let tools = h_flex()
            .gap_1()
            .child(
                icon_button("source-add", IconName::Plus, "Add")
                    .disabled(self.session.is_err())
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(
                icon_button("source-delete", IconName::Minus, "Remove")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            )
            .child(
                icon_button("source-duplicate", IconName::Copy, "Duplicate")
                    .disabled(!selected)
                    .on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
            );
        let changes = self
            .session
            .as_ref()
            .map(|session| session.editor.changes());
        let changes = changes.unwrap_or_default();
        let rows: Vec<_> = self
            .session
            .iter()
            .flat_map(|session| session.editor.sources())
            .enumerate()
            .map(|(row, (id, saved))| {
                let config = &saved.profile.config;
                let name = SharedString::from(config.name.clone());
                let changed = changes.iter().any(|change| change.id == id);
                let content = h_flex()
                    .gap_1p5()
                    .child(engine_icon(config.engine, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(changed, |this| this.text_color(cx.theme().info))
                            .child(name.clone()),
                    );
                div()
                    .id(("data-source", row))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(name)
                    .child(
                        list_row(("data-source-item", row), self.selected == Some(id))
                            .child(content)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select(Some(id), window, cx);
                            })),
                    )
            })
            .collect();
        list_pane("data-source-list", tools, rows, cx)
    }

    /// The picker while adding, or else the form of the data source shown.
    fn detail(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some((picker, _)) = &self.picker {
            return div()
                .p_3()
                .child(div().w(PICKER_WIDTH).child(picker.clone()))
                .into_any_element();
        }
        match self.shown_source() {
            Some(saved) => self.form(saved, cx).into_any_element(),
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .children(self.session.is_ok().then_some("No data sources"))
                .into_any_element(),
        }
    }

    /// How the last thing done went.
    fn outcome(&self, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let failure = self.session.as_ref().err().or(self.failure.as_ref());
        let (id, text, color) = match (failure, &self.test) {
            (Some(failure), _) => ("source-error", failure.clone(), theme.danger),
            (None, Some(Test::Failed(error))) => {
                ("source-test-result", error.clone(), theme.danger)
            }
            (None, Some(Test::UnknownHost(key))) => {
                let text = format!("Unknown host key: {}", key.fingerprint());
                ("source-test-result", text.into(), theme.warning)
            }
            (None, Some(Test::Connected(server))) => {
                ("source-test-result", server.clone(), theme.success)
            }
            (None, Some(Test::Running(_)) | None) => return None,
        };
        let whole = text.clone();
        let text = line(id, text)
            .truncate()
            .text_color(color)
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        Some(text.into_any_element())
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editable = self.session.is_ok() && self.name_error.is_none() && self.picker.is_none();
        let testing = matches!(self.test, Some(Test::Running(_)));
        let trust = matches!(self.test, Some(Test::UnknownHost(_))).then(|| {
            Button::new("source-trust-host")
                .outline()
                .small()
                .label("Trust")
                .on_click(cx.listener(|this, _, _, cx| this.trust_host(cx)))
        });
        h_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().children(self.outcome(cx)))
            .children(trust)
            .child(
                Button::new("source-test")
                    .outline()
                    .small()
                    .label("Test connection")
                    .loading(testing)
                    .disabled(testing || self.shown_source().is_none() || self.picker.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.start_test(cx))),
            )
            .child(
                Button::new("source-revert")
                    .outline()
                    .small()
                    .label("Revert")
                    .disabled(!self.has_unsaved_changes() && self.name_error.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .child(
                Button::new("source-apply")
                    .outline()
                    .small()
                    .label("Apply")
                    .disabled(!self.can_apply())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apply(window, cx);
                    })),
            )
            .child(
                Button::new("source-ok")
                    .primary()
                    .small()
                    .label("OK")
                    .disabled(!editable)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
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

    /// The list and its border reach the edges.
    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}

impl Render for DataSourcesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id("data-sources")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .items_start()
            .text_sm()
            .child(self.list(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("data-source-page")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.detail(cx)),
                    )
                    .child(self.footer(cx)),
            )
    }
}

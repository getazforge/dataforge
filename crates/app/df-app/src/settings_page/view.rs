//! How the tab looks.

use df_core::settings::settings;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeMode, h_flex, v_flex};
use gpui_kit::*;

use super::{APPEARANCE, CloseRequested, SettingsChanged, SettingsPanel};
use crate::editor_area::{TabTitle, tab_list};

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "SettingsPanel";

const LIST_WIDTH: Pixels = px(240.);

impl SettingsPanel {
    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut pages: Vec<&'static str> = settings().iter().map(|setting| setting.page).collect();
        pages.dedup();
        pages.push(APPEARANCE);
        let rows = pages.into_iter().enumerate().map(|(row, page)| {
            ListItem::new(("settings-page", row))
                .selected(self.page == page)
                .text_sm()
                .child(page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        });
        v_flex()
            .w(LIST_WIDTH)
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
    }

    fn themes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = cx.theme().mode;
        let modes = [
            ("theme-dark", "Dark", ThemeMode::Dark),
            ("theme-light", "Light", ThemeMode::Light),
        ];
        h_flex()
            .gap_4()
            .child("Theme")
            .children(modes.map(|(id, name, mode)| {
                Radio::new(id)
                    .label(name)
                    .checked(mode == current)
                    .on_change(cx.listener(move |this, _, _, cx| this.choose_theme(mode, cx)))
            }))
    }

    /// One box per setting of the chosen page, then why the last change was not saved.
    fn page_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let boxes = settings()
            .iter()
            .filter(|setting| setting.page == self.page)
            .map(|setting| {
                let key = setting.key;
                Checkbox::new(key)
                    .label(setting.label)
                    .checked(self.settings.is_on(key).unwrap_or(setting.default))
                    .on_click(cx.listener(move |this, &on, _, cx| this.switch(key, on, cx)))
            })
            .collect::<Vec<_>>();
        let error = self.save_error.clone().map(|error| {
            div()
                .id("settings-error")
                .test_support()
                .role(Role::Label)
                .aria_label(error.clone())
                .text_color(cx.theme().danger)
                .child(error)
        });
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_3()
            .children((self.page == APPEARANCE).then(|| self.themes(cx)))
            .children(boxes)
            .children(error)
    }
}

impl EventEmitter<PanelEvent> for SettingsPanel {}

impl EventEmitter<CloseRequested> for SettingsPanel {}

impl EventEmitter<SettingsChanged> for SettingsPanel {}

impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for SettingsPanel {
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

impl Panel for SettingsPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = TabTitle {
            icon: Icon::new(IconName::Settings).small().into_any_element(),
            name: "Settings".into(),
            source: None,
            shown: self.shown,
        };
        title.render("close-settings".into(), |cx| cx.emit(CloseRequested), cx)
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id("settings")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .items_start()
            .text_sm()
            .child(self.pages(cx))
            .child(self.page_settings(cx))
    }
}

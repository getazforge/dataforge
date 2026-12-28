//! How the tab looks.

use df_core::settings::settings;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{CloseRequested, SettingsChanged, SettingsPanel};

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "SettingsPanel";

const LIST_WIDTH: Pixels = px(240.);

impl SettingsPanel {
    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut pages: Vec<&'static str> = settings().iter().map(|setting| setting.page).collect();
        pages.dedup();
        let rows = pages.into_iter().enumerate().map(|(row, page)| {
            ListItem::new(("settings-page", row))
                .selected(self.page == page)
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

    fn dump(&self, _: &App) -> PanelState {
        PanelState::new(PANEL_NAME)
    }
}

impl Panel for SettingsPanel {
    // As a console's: the locked dock area offers no close button of its own.
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::editor_area::tab_row;
        tab_row(cx).gap_1().child("Settings").child(
            Button::new("close-settings")
                .icon(IconName::Close)
                .xsmall()
                .ghost()
                .tab_stop(false)
                .on_click(cx.listener(|_, _, _, cx| {
                    // The click would otherwise also select the tab being closed.
                    cx.stop_propagation();
                    cx.emit(CloseRequested);
                })),
        )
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
            .child(self.pages(cx))
            .child(self.page_settings(cx))
    }
}

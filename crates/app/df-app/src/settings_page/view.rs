//! How the tab looks.

use df_core::settings::settings;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::input::Input;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeMode, h_flex};
use gpui_kit::*;

use super::{APPEARANCE, CloseRequested, SettingsChanged, SettingsPanel, THEME};
use crate::editor_area::{TabTitle, tab_list};
use crate::form_layout::{PAGE_WIDTH, check_row, group, line, list_pane, list_row, row};

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "SettingsPanel";

impl SettingsPanel {
    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let search = div()
            .id("settings-search")
            .test_support()
            .w_full()
            .capture_action(cx.listener(Self::clear_search))
            .child(
                Input::new(&self.search)
                    .small()
                    .aria_label("Search")
                    .cleanable(true)
                    .prefix(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        let rows: Vec<_> = self
            .found(cx)
            .into_iter()
            .enumerate()
            .map(|(row, page)| {
                list_row(("settings-page", row), self.page == page)
                    .child(page)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = page;
                        cx.notify();
                    }))
            })
            .collect();
        list_pane("settings-pages", search, rows, cx)
    }

    fn themes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = cx.theme().mode;
        let modes = [
            ("theme-dark", "Dark", ThemeMode::Dark),
            ("theme-light", "Light", ThemeMode::Light),
        ];
        row(THEME).gap_4().children(modes.map(|(id, name, mode)| {
            Radio::new(id)
                .label(name)
                .checked(mode == current)
                .on_change(cx.listener(move |this, _, _, cx| this.choose_theme(mode, cx)))
        }))
    }

    /// One box per setting of the chosen page, then why the last change was not saved.
    fn page_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let boxes = settings()
            .iter()
            .filter(|setting| setting.page == self.page)
            .map(|setting| {
                let key = setting.key;
                let checkbox = Checkbox::new(key)
                    .label(setting.label)
                    .checked(self.settings.is_on(key).unwrap_or(setting.default))
                    .on_click(cx.listener(move |this, &on, _, cx| this.switch(key, on, cx)));
                check_row(checkbox)
            })
            .collect::<Vec<_>>();
        let error = self.save_error.clone();
        let error = error.map(|error| line("settings-error", error).text_color(cx.theme().danger));
        div()
            .id("settings-page")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(
                group(self.page, cx)
                    .p_3()
                    .max_w(PAGE_WIDTH)
                    .children((self.page == APPEARANCE).then(|| self.themes(cx)))
                    .children(boxes)
                    .children(error),
            )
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
            tint: None,
        };
        title.render("close-settings".into(), |cx| cx.emit(CloseRequested), cx)
    }

    /// The list and its border reach the edges.
    fn inner_padding(&self, _: &App) -> bool {
        false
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

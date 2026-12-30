//! How the tab looks.

use df_core::settings::{CODE_STYLE, CSV_FORMATS};
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::input::{Escape, Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{
    AI_ACCESS, CloseRequested, PASSWORDS, SHORTCUTS, SettingsPanel, StorageChanged, found_on,
};
use crate::editor_area::{TabTitle, tab_list};
use crate::form_layout::{PAGE_WIDTH, group, list_pane, list_row};

/// The name the tab goes by in a captured layout.
pub const PANEL_NAME: &str = "SettingsPanel";

impl SettingsPanel {
    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let search = search_field("settings-search", &self.search, cx);
        let rows: Vec<_> = self
            .found(cx)
            .into_iter()
            .enumerate()
            .map(|(row, page)| {
                list_row(("settings-page", row), self.page == page, cx)
                    .child(page)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = page;
                        cx.notify();
                    }))
            })
            .collect();
        list_pane("settings-pages", search, rows, cx)
    }

    /// The settings of the chosen page that the search finds.
    fn page_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = match self.page {
            CSV_FORMATS => self.csv_page(cx),
            PASSWORDS => self.passwords_page(cx),
            AI_ACCESS => self.ai_access_page(cx),
            SHORTCUTS => self.shortcuts_page(cx),
            page => {
                let query = self.search.read(cx).value();
                let mut groups: Vec<(&str, Vec<AnyElement>)> = Vec::new();
                for setting in found_on(page, &query) {
                    let field = self.field(setting, cx);
                    match groups.last_mut() {
                        Some((title, fields)) if *title == setting.group => fields.push(field),
                        _ => groups.push((setting.group, vec![field])),
                    }
                }
                let groups = groups.into_iter().map(|(title, fields)| {
                    let title = if title.is_empty() { page } else { title };
                    group(title, cx).children(fields)
                });
                v_flex()
                    .p_3()
                    .gap_4()
                    .children(groups.collect::<Vec<_>>())
                    .children((page == CODE_STYLE).then(|| self.preview.render(cx)))
                    .into_any_element()
            }
        };
        div()
            .id("settings-page")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(div().max_w(PAGE_WIDTH).child(page))
    }
}

/// A search field, which Escape empties.
pub(super) fn search_field(
    id: &'static str,
    state: &Entity<InputState>,
    cx: &mut Context<SettingsPanel>,
) -> impl IntoElement + use<> {
    let searched = state.clone();
    div()
        .id(id)
        .test_support()
        .w_full()
        .capture_action(cx.listener(move |_, _: &Escape, window, cx| {
            searched.update(cx, |search, cx| search.set_value("", window, cx));
            cx.notify();
        }))
        .child(
            Input::new(state)
                .small()
                .aria_label("Search")
                .cleanable(true)
                .prefix(
                    Icon::new(IconName::Search)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}

impl EventEmitter<PanelEvent> for SettingsPanel {}

impl EventEmitter<CloseRequested> for SettingsPanel {}

impl EventEmitter<StorageChanged> for SettingsPanel {}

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
        if active {
            self.passwords.load();
            self.ai_sources.load();
        }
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
            mark: None,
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

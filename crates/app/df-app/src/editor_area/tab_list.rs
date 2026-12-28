//! The list of a group's tabs, to reach those that do not fit.

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::dock::{Panel, PanelId};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::*;

use super::EditorArea;
use super::tab_menu::area_of;
use crate::icons::icon_button;

/// The button at the end of the tabs of the group that shows this panel; none for a lone
/// tab.
pub(crate) fn tab_list<P: Panel>(cx: &mut Context<P>) -> Option<impl IntoElement + use<P>> {
    let id = PanelId::from(cx.entity_id());
    let (_, tabs) = area_of(id, cx)?;
    if tabs.len() < 2 {
        return None;
    }
    let button = icon_button(("tab-list", cx.entity_id()), IconName::ChevronDown, "Tabs")
        .xsmall()
        .tab_stop(false);
    Some(
        button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
            let Some((area, tabs)) = area_of(id, cx) else {
                return menu;
            };
            let names = tabs
                .into_iter()
                .filter_map(|tab| Some((tab, area.read(cx).tab_name(tab, cx)?)))
                .collect::<Vec<_>>();
            names.into_iter().fold(menu, |menu, (tab, name)| {
                let area = area.clone();
                menu.item(PopupMenuItem::new(name).checked(tab == id).on_click(
                    move |_, window, cx| {
                        let area = area.clone();
                        // After the menu has closed and given the focus back.
                        window.defer(cx, move |window, cx| {
                            area.update(cx, |area, cx| area.show(tab, window, cx));
                        });
                    },
                ))
            })
        }),
    )
}

impl EditorArea {
    fn tab_name(&self, id: PanelId, cx: &App) -> Option<SharedString> {
        let Some(number) = self.number_of(id) else {
            let is_sources = self.data_sources_id() == Some(id);
            return Some(
                if is_sources {
                    "Data sources"
                } else {
                    "Settings"
                }
                .into(),
            );
        };
        Some(self.consoles.get(&number)?.panel.read(cx).name())
    }

    /// Brings a tab to the front of its group, with the focus in it.
    fn show(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area
            .update(cx, |area, cx| area.select_panel(id, window, cx));
        match self.number_of(id) {
            Some(number) => self.focus(number, window, cx),
            None if self.data_sources_id() == Some(id) => self.open_data_sources(window, cx),
            None => self.open_settings(window, cx),
        }
    }
}

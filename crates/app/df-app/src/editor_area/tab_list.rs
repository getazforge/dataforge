//! The list of a group's tabs, to reach those that do not fit.

use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{Panel, PanelId};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Side, Sizable};
use gpui_kit::*;

use super::tab_menu::area_of;
use crate::diagram_view;
use crate::engine_icon::engine_icon;
use crate::icons::icon_button;
use crate::popup::{list_icon, marked_item};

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
                .filter_map(|tab| {
                    let area = area.read(cx);
                    let Some(number) = area.number_of(tab) else {
                        let name = area.diagram(tab)?.read(cx).name();
                        return Some((tab, name, None, diagram_view::ICON));
                    };
                    let console = area.consoles.get(&number)?.panel.read(cx);
                    let engine = console.backend().source().ok().map(|source| source.engine);
                    Some((tab, console.name(), engine, IconName::SquareTerminal))
                })
                .collect::<Vec<_>>();
            let menu = menu.check_side(Side::Right);
            names
                .into_iter()
                .fold(menu, |menu, (tab, name, engine, icon)| {
                    let area = area.clone();
                    menu.item(
                        marked_item(name, move |cx| match engine {
                            Some(engine) => engine_icon(engine, cx).into_any_element(),
                            None => list_icon(icon).into_any_element(),
                        })
                        .checked(tab == id)
                        .on_click(move |_, window, cx| {
                            let area = area.clone();
                            // After the menu has closed and given the focus back.
                            window.defer(cx, move |window, cx| {
                                area.update(cx, |area, cx| area.show_tab(tab, window, cx));
                            });
                        }),
                    )
                })
        }),
    )
}

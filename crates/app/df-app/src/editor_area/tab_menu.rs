//! The context menu of the editor area's tabs.

use df_core::commands::commands;
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{Panel, PanelId};
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenu};
use gpui_kit::*;

use super::{EditorArea, PaneCommand};
use crate::popup::{command_item, menu_item};

/// The editor areas the menu can act on: a tab knows its panel, not its area.
#[derive(Default)]
struct Areas(Vec<WeakEntity<EditorArea>>);

impl Global for Areas {}

#[derive(Clone, Copy)]
enum Entry {
    Close,
    CloseOthers,
    CloseAll,
    CloseRight,
}

/// The row a tab's title is built in; right-clicking it opens the tab's menu.
pub(super) fn tab_row<P: Panel>(cx: &mut Context<P>) -> ContextMenu<Stateful<Div>> {
    let id = PanelId::from(cx.entity_id());
    h_flex()
        .id(("editor-tab", cx.entity_id()))
        .context_menu(move |menu, _, cx| entries(menu, id, cx))
}

/// The area the tab is in, and the tabs of its group.
pub(super) fn area_of(id: PanelId, cx: &App) -> Option<(Entity<EditorArea>, Vec<PanelId>)> {
    cx.try_global::<Areas>()?.0.iter().find_map(|area| {
        let area = area.upgrade()?;
        let tabs = area.read(cx).tabs_beside(id, cx)?;
        Some((area, tabs))
    })
}

/// Does something with the area after the menu has closed and given the focus back.
fn later(
    area: &Entity<EditorArea>,
    does: impl Fn(&mut EditorArea, &mut Window, &mut Context<EditorArea>) + Clone + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let area = area.clone();
    move |_, window, cx| {
        let (area, does) = (area.clone(), does.clone());
        window.defer(cx, move |window, cx| {
            area.update(cx, |area, cx| does(area, window, cx));
        });
    }
}

fn entries(menu: PopupMenu, id: PanelId, cx: &App) -> PopupMenu {
    let Some((area, tabs)) = area_of(id, cx) else {
        return menu;
    };
    let item = |item_id, label, icon, entry: Entry| {
        let targets = targets(entry, &tabs, id);
        menu_item(item_id, label, icon, None)
            .disabled(targets.is_empty())
            .on_click(later(&area, move |area, window, cx| {
                area.close_tabs(targets.clone(), window, cx)
            }))
    };
    let reopen = menu_item(
        "reopen-tab",
        "Reopen Closed Tab",
        Some(IconName::RotateCcw),
        None,
    )
    .disabled(!area.read(cx).can_reopen())
    .on_click(later(&area, EditorArea::reopen_closed));
    let menu = menu
        .item(item(
            "close-tab",
            "Close",
            Some(IconName::Close),
            Entry::Close,
        ))
        .item(item(
            "close-other-tabs",
            "Close Other Tabs",
            None,
            Entry::CloseOthers,
        ))
        .item(item(
            "close-all-tabs",
            "Close All Tabs",
            None,
            Entry::CloseAll,
        ))
        .item(item(
            "close-right-tabs",
            "Close Tabs to the Right",
            None,
            Entry::CloseRight,
        ))
        .separator()
        .item(reopen)
        .separator();
    let menu = pane_entries(menu, &area, id, cx);
    console_entries(menu, &area, id, cx)
}

fn pane_entries(menu: PopupMenu, area: &Entity<EditorArea>, id: PanelId, cx: &App) -> PopupMenu {
    let panes = area.read(cx).panes_of(id, cx);
    let commands = commands().iter();
    commands
        .filter_map(|command| Some((command, PaneCommand::of(command)?)))
        // With one pane there is no other to name.
        .filter(|(_, does)| *does != PaneCommand::Move || area.read(cx).groups(cx).len() > 1)
        .fold(menu, |menu, (command, does)| {
            menu.item(
                command_item(command, cx)
                    .disabled(!panes.accepts(does))
                    .on_click(later(area, move |area, window, cx| {
                        area.run_on_tab(does, id, window, cx)
                    })),
            )
        })
}

/// What a console's tab has and no other.
fn console_entries(menu: PopupMenu, area: &Entity<EditorArea>, id: PanelId, cx: &App) -> PopupMenu {
    let Some(number) = area.read(cx).number_of(id) else {
        return menu;
    };
    let rename = menu_item(
        "rename-tab",
        "Rename…",
        Some(IconName::TextCursorInput),
        None,
    )
    .disabled(!area.read(cx).can_rename(number))
    .on_click(later(area, move |area, window, cx| {
        area.ask_to_rename(number, window, cx)
    }));
    let duplicate =
        menu_item("duplicate-tab", "Duplicate", Some(IconName::Copy), None)
            .on_click(later(area, move |area, window, cx| {
                area.duplicate(id, window, cx)
            }));
    menu.separator().item(rename).item(duplicate)
}

/// The tabs `entry` closes, from left to right.
fn targets(entry: Entry, tabs: &[PanelId], id: PanelId) -> Vec<PanelId> {
    let at = tabs.iter().position(|tab| *tab == id);
    let mut targets = tabs.to_vec();
    match entry {
        Entry::Close => targets.retain(|tab| *tab == id),
        Entry::CloseOthers => targets.retain(|tab| *tab != id),
        Entry::CloseAll => {}
        Entry::CloseRight => {
            targets.drain(..at.map_or(targets.len(), |at| at + 1));
        }
    }
    targets
}

impl EditorArea {
    /// Lets the tabs' menus find this area.
    pub(super) fn offer_tab_menu(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let areas = &mut cx.default_global::<Areas>().0;
        areas.retain(|area| area.is_upgradable() && *area != this);
        areas.push(this);
    }

    /// The tabs of the group that holds `id`.
    fn tabs_beside(&self, id: PanelId, cx: &App) -> Option<Vec<PanelId>> {
        let group = self.groups(cx).into_iter().find(|g| g.tabs.contains(&id))?;
        Some(group.tabs)
    }
}

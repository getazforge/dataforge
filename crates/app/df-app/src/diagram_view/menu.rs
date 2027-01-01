//! The menus of the canvas, the cards and the notes.

use df_core::NodeAction;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::DiagramPanel;
use crate::popup::{after_menu, menu_item};

/// An item that does something with the diagram once its menu has closed.
fn item(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    panel: &WeakEntity<DiagramPanel>,
    does: impl Fn(&mut DiagramPanel, &mut Window, &mut Context<DiagramPanel>) + Clone + 'static,
) -> PopupMenuItem {
    let panel = panel.clone();
    menu_item(id, title, Some(icon), None).on_click(move |_, window, cx| {
        let (panel, does) = (panel.clone(), does.clone());
        after_menu(window, cx, move |window, cx| {
            // The tab may have been closed.
            let _ = panel.update(cx, |panel, cx| does(panel, window, cx));
        });
    })
}

pub(super) fn of_canvas(
    menu: PopupMenu,
    panel: &WeakEntity<DiagramPanel>,
    window: &Window,
) -> PopupMenu {
    let at = window.mouse_position();
    menu.item(item(
        "add-note",
        "Add note…",
        IconName::StickyNote,
        panel,
        move |panel, window, cx| panel.add_note(at, window, cx),
    ))
}

pub(super) fn of_card(
    menu: PopupMenu,
    panel: &WeakEntity<DiagramPanel>,
    index: usize,
    cx: &App,
) -> PopupMenu {
    let Some(shown) = panel.upgrade() else {
        return menu;
    };
    let diagram = shown.read(cx).diagram();
    let Some(node) = diagram.and_then(|diagram| diagram.nodes().get(index)) else {
        return menu;
    };
    let offered = NodeAction::ALL.into_iter().filter(|it| node.offers(*it));
    offered.fold(menu, |menu, action| {
        let table = node.table.clone();
        let (id, icon) = match action {
            NodeAction::RemoveFromDiagram => ("remove-card", IconName::EyeOff),
            NodeAction::NewColumn => ("new-column", IconName::Plus),
        };
        let does = move |panel: &mut DiagramPanel, window: &mut Window, cx: &mut Context<_>| {
            match action {
                NodeAction::RemoveFromDiagram => panel.change(|it| it.remove(&table), cx),
                NodeAction::NewColumn => panel.new_column(&table, window, cx),
            }
        };
        menu.item(item(id, action.label(), icon, panel, does))
    })
}

pub(super) fn of_note(
    menu: PopupMenu,
    panel: &WeakEntity<DiagramPanel>,
    index: usize,
) -> PopupMenu {
    menu.item(item(
        "edit-note",
        "Edit note…",
        IconName::Pencil,
        panel,
        move |panel, window, cx| panel.edit_note(index, window, cx),
    ))
    .item(item(
        "remove-note",
        "Remove note",
        IconName::Trash,
        panel,
        move |panel, _, cx| panel.change(|it| it.remove_note(index), cx),
    ))
}

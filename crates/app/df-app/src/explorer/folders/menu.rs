//! What the menus offer to arrange the data sources.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::{Arranged, joined, not_moved};
use crate::backend::SourceKey;
use crate::explorer::ExplorerPanel;
use crate::popup::{self, menu_icon};

/// Adds an item that does something in the explorer.
pub(in crate::explorer) fn item(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    panel: &WeakEntity<ExplorerPanel>,
    does: impl Fn(&mut ExplorerPanel, &mut Window, &mut Context<ExplorerPanel>) + 'static,
) -> PopupMenuItem {
    let panel = panel.clone();
    popup::menu_item(id, title, Some(icon), None).on_click(move |_, window, cx| {
        // The explorer is gone only while the window closes.
        let _ = panel.update(cx, |panel, cx| does(panel, window, cx));
    })
}

/// Adds where `what` can be moved to.
pub(in crate::explorer) fn move_submenu(
    menu: PopupMenu,
    what: Arranged,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let icon = Some(menu_icon(Some(IconName::FolderInput)));
    let panel = panel.clone();
    menu.submenu_with_icon(icon, "Move", window, cx, move |menu, _, cx| {
        let Some(explorer) = panel.upgrade() else {
            return menu;
        };
        let explorer = explorer.read(cx);
        let mut menu = menu;
        if let Arranged::Source(key) = what {
            let [above, below] = explorer.neighbours(key);
            let towards = |id, title, icon, other: Option<SourceKey>| {
                item(id, title, icon, &panel, move |this, _, cx| {
                    if let Some(other) = other {
                        this.reorder(key, other, cx);
                    }
                })
                .disabled(other.is_none())
            };
            menu = menu
                .item(towards("move-up", "Up", IconName::ArrowUp, above))
                .item(towards("move-down", "Down", IconName::ArrowDown, below))
                .separator();
        }
        let current = explorer.folder_of(&what);
        let to = |folder: Option<String>| {
            let (what, panel) = (what.clone(), panel.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = panel.update(cx, |this, cx| {
                    if let Err(error) = this.place(&what, folder.as_deref(), cx) {
                        not_moved(&error, cx);
                    }
                });
            }
        };
        let top = popup::menu_item("move-top", "Top level", Some(IconName::ListTree), None);
        menu = menu.item(top.disabled(current.is_none()).on_click(to(None)));
        for path in explorer.layout.folders() {
            // A folder cannot go into itself.
            let itself =
                |moved: &String| path == moved || path.starts_with(&joined(Some(moved), ""));
            if matches!(&what, Arranged::Folder(moved) if itself(moved)) {
                continue;
            }
            menu = menu.item(
                PopupMenuItem::new(path.to_owned())
                    .icon(menu_icon(Some(IconName::Folder)))
                    .disabled(current == Some(path))
                    .on_click(to(Some(path.to_owned()))),
            );
        }
        let what = what.clone();
        menu.separator().item(item(
            "move-new-folder",
            "Folder…",
            IconName::FolderPlus,
            &panel,
            move |this, window, cx| this.ask_folder(what.clone(), window, cx),
        ))
    })
}

/// Fills `menu` with what the folder offers.
pub(in crate::explorer) fn folder_menu(
    menu: PopupMenu,
    path: &str,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let [parent, renamed, deleted] = [(); 3].map(|()| path.to_owned());
    let menu = menu.min_w(popup::MENU_WIDTH).item(item(
        "folder-new",
        "New folder",
        IconName::FolderPlus,
        panel,
        move |this, window, cx| this.new_folder(Some(parent.clone()), window, cx),
    ));
    let menu = menu.item(item(
        "folder-rename",
        "Rename",
        IconName::TextCursorInput,
        panel,
        move |this, window, cx| this.rename_folder(renamed.clone(), window, cx),
    ));
    move_submenu(menu, Arranged::Folder(path.to_owned()), panel, window, cx)
        .separator()
        .item(item(
            "folder-delete",
            "Delete",
            IconName::Trash,
            panel,
            // What it holds stays, a level up.
            move |this, _, cx| this.change_layout(cx, |layout| layout.delete_folder(&deleted)),
        ))
}

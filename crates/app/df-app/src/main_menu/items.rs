//! What a menu contains: a section of commands each, one of them in a submenu.

use std::cell::RefCell;
use std::rc::Rc;

use df_core::commands::{Command, Menu};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use crate::palette::PaletteHost;
use crate::popup::{self, menu_icon};

/// Fills `popup` with the sections of `menu`, as they can run when it opens (`rows`:
/// the focus was in the grid of an open table), and
/// puts the focus handles of its submenus in `submenus`.
pub(super) fn fill(
    mut popup: PopupMenu,
    menu: &Menu,
    rows: bool,
    palette: &Entity<PaletteHost>,
    submenus: &Rc<RefCell<Vec<FocusHandle>>>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    popup = popup.min_w(popup::MENU_WIDTH);
    for (position, section) in menu.sections.iter().enumerate() {
        if position > 0 {
            popup = popup.separator();
        }
        match section
            .first()
            .and_then(|command| command.group().submenu())
        {
            Some(title) => {
                let (section, palette) = (section.clone(), palette.clone());
                let submenus = submenus.clone();
                let icon = Some(menu_icon(Some(IconName::FileCode)));
                popup = popup.submenu_with_icon(icon, title, window, cx, move |submenu, _, cx| {
                    submenus.borrow_mut().push(submenu.focus_handle(cx));
                    section.iter().fold(submenu, |submenu, command| {
                        submenu.item(item(command, rows, &palette, cx))
                    })
                });
            }
            None => {
                for command in section {
                    popup = popup.item(item(command, rows, palette, cx));
                }
            }
        }
    }
    popup
}

fn item(
    command: &'static Command,
    rows: bool,
    palette: &Entity<PaletteHost>,
    cx: &App,
) -> PopupMenuItem {
    let enabled = palette.read(cx).can_run(command, rows, cx);
    let palette = palette.clone();
    popup::command_item(command)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            let palette = palette.clone();
            // The command runs once the menu has closed and given the focus back, as it
            // does after the palette's dialog. The menu closes on an event queued after
            // this handler, hence the two turns.
            window.defer(cx, move |window, cx| {
                window.defer(cx, move |window, cx| {
                    palette.update(cx, |palette, cx| palette.run(command, window, cx));
                });
            });
        })
}

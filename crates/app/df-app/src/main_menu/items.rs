//! What a menu contains: a section of commands each, one of them in a submenu.

use std::cell::RefCell;
use std::rc::Rc;

use df_core::commands::{Command, Menu};
use df_core::keymap::Keymap;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use crate::palette::{PaletteHost, command_row};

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
                popup = popup.submenu(title, window, cx, move |submenu, _, cx| {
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
    let chord = command
        .chord(&Keymap::base())
        .map(|chord| SharedString::from(chord.to_string()));
    let enabled = palette.read(cx).can_run(command, rows, cx);
    let palette = palette.clone();
    PopupMenuItem::element(move |_, cx| {
        command_row(command.title(), chord.clone(), cx)
            .id(command.id())
            .test_support()
    })
    .accessibility_label(command.title())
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

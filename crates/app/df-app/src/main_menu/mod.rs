//! The menu bar at the top of the window: the core's main menu. An item runs, and is
//! enabled, as the same command in the palette.

#[cfg(test)]
mod tests;

use df_core::commands::{self, Command, Menu};
use df_core::keymap::Keymap;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex};
use gpui_kit::*;

use crate::palette::{PaletteHost, command_row};

pub fn main_menu(palette: &Entity<PaletteHost>, cx: &App) -> impl IntoElement {
    h_flex()
        .id("main-menu")
        .role(Role::MenuBar)
        .test_support()
        .gap_1()
        .px_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .children(commands::main_menu().into_iter().map(|menu| {
            let palette = palette.clone();
            Button::new(SharedString::from(format!("menu-{}", menu.title)))
                .label(menu.title)
                .ghost()
                .small()
                .dropdown_menu(move |popup, window, cx| fill(popup, &menu, &palette, window, cx))
        }))
}

/// Fills `popup` with the sections of `menu`, as they can run when it opens.
fn fill(
    mut popup: PopupMenu,
    menu: &Menu,
    palette: &Entity<PaletteHost>,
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
                popup = popup.submenu(title, window, cx, move |submenu, _, cx| {
                    section.iter().fold(submenu, |submenu, command| {
                        submenu.item(item(command, &palette, cx))
                    })
                });
            }
            None => {
                for command in section {
                    popup = popup.item(item(command, palette, cx));
                }
            }
        }
    }
    popup
}

fn item(command: &'static Command, palette: &Entity<PaletteHost>, cx: &App) -> PopupMenuItem {
    let chord = command
        .chord(&Keymap::base())
        .map(|chord| SharedString::from(chord.to_string()));
    let enabled = palette.read(cx).can_run(command, cx);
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

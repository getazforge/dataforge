//! The menu button and, in place of the project's name while a menu is open, the titles
//! with that menu under its own. The bar holds that state itself, as gpui-kit's
//! dropdown does not let another control say which menu is open.

use std::cell::RefCell;
use std::rc::Rc;

use df_core::commands::{self, Menu};
use gpui_kit::assets::IconName;
use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::base::actions::{SelectLeft, SelectRight};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Selectable, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::items;
use crate::grid;
use crate::icons::icon_button;
use crate::palette::PaletteHost;

/// `closed` is what follows the button while no menu is open.
pub fn main_menu(palette: &Entity<PaletteHost>, closed: AnyElement) -> impl IntoElement {
    MainMenu {
        palette: palette.clone(),
        closed,
    }
}

#[derive(IntoElement)]
struct MainMenu {
    palette: Entity<PaletteHost>,
    closed: AnyElement,
}

#[derive(Default)]
struct Bar {
    open: Option<OpenMenu>,
}

struct OpenMenu {
    index: usize,
    popup: Entity<PopupMenu>,
    /// The focus handles of its submenus, drawn or not.
    submenus: Vec<FocusHandle>,
    /// What had the focus before the bar opened its first menu.
    return_to: Option<FocusHandle>,
    _dismissed: Subscription,
}

impl Bar {
    fn is_open(&self, index: usize) -> bool {
        self.open.as_ref().is_some_and(|open| open.index == index)
    }

    /// Opens the menu at `index` in place of the one that is open, if any.
    fn show(
        &mut self,
        index: usize,
        palette: &Entity<PaletteHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let return_to = match self.open.take() {
            Some(open) => open.return_to,
            None => window.focused(cx),
        };
        let menu: Menu = commands::main_menu().swap_remove(index);
        let rows = return_to
            .as_ref()
            .is_some_and(|focus| grid::takes_row_commands(focus, window, cx));
        let submenus = Rc::new(RefCell::new(Vec::new()));
        let popup = PopupMenu::build(window, cx, |popup, window, cx| {
            items::fill(popup, &menu, rows, palette, &submenus, window, cx)
        });
        // Escape, a press outside and a chosen item all dismiss the menu.
        let dismissed = cx.subscribe_in(&popup, window, |bar, _, _: &DismissEvent, window, cx| {
            bar.close(window, cx);
        });
        popup.focus_handle(cx).focus(window, cx);
        self.open = Some(OpenMenu {
            index,
            popup,
            submenus: submenus.take(),
            return_to,
            _dismissed: dismissed,
        });
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.take() else {
            return;
        };
        // Focus that a press outside the menu has moved elsewhere stays there.
        if window.focused(cx).is_none() || open.popup.focus_handle(cx).contains_focused(window, cx)
        {
            match open.return_to {
                Some(handle) => handle.focus(window, cx),
                None => window.blur(cx),
            }
        }
        cx.notify();
    }

    /// Opens the first menu, or closes the open one.
    fn press_button(
        &mut self,
        palette: &Entity<PaletteHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.open.as_ref().map_or(0, |open| open.index);
        self.toggle(open, palette, window, cx);
    }

    fn toggle(
        &mut self,
        index: usize,
        palette: &Entity<PaletteHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_open(index) {
            self.close(window, cx);
        } else {
            self.show(index, palette, window, cx);
        }
    }

    /// Opens the menu `by` places to the right of the open one, wrapping around.
    fn step(
        &mut self,
        by: usize,
        count: usize,
        palette: &Entity<PaletteHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.open {
            self.show((open.index + by) % count, palette, window, cx);
        }
    }

    /// Closes the submenu on screen, leaving its menu open. gpui-kit's own Left only
    /// takes the focus out of a submenu, and keeps drawing it.
    fn close_submenu(
        &mut self,
        palette: &Entity<PaletteHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.open else {
            return;
        };
        let menu = open.popup.focus_handle(cx);
        // Only a submenu that is drawn is inside its menu.
        if open.submenus.iter().any(|sub| menu.contains(sub, window)) {
            cx.stop_propagation();
            // A menu's selection, which draws the submenu, cannot be cleared from
            // outside: a new menu in the same place has none.
            self.show(open.index, palette, window, cx);
        }
    }
}

impl RenderOnce for MainMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bar = window.use_keyed_state("main-menu-bar", cx, |_, _| Bar::default());
        let menus = commands::main_menu();
        let count = menus.len();
        let open = bar
            .read(cx)
            .open
            .as_ref()
            .map(|open| (open.index, open.popup.clone()));
        let palette = self.palette;

        h_flex()
            .id("main-menu")
            .role(Role::MenuBar)
            .test_support()
            .gap_1()
            // Before the open menu handles it.
            .capture_action(window.listener_for(&bar, {
                let palette = palette.clone();
                move |bar, _: &SelectLeft, window, cx| bar.close_submenu(&palette, window, cx)
            }))
            // What the open menu had no use for moves along the bar.
            .on_action(window.listener_for(&bar, {
                let palette = palette.clone();
                move |bar, _: &SelectLeft, window, cx| {
                    bar.step(count - 1, count, &palette, window, cx)
                }
            }))
            .on_action(window.listener_for(&bar, {
                let palette = palette.clone();
                move |bar, _: &SelectRight, window, cx| bar.step(1, count, &palette, window, cx)
            }))
            .child(on_press(
                icon_button("main-menu-button", IconName::Menu, "Main menu"),
                &bar,
                window,
                {
                    let palette = palette.clone();
                    move |bar, window, cx| bar.press_button(&palette, window, cx)
                },
            ))
            .map(|this| match open {
                None => this.child(self.closed),
                Some((open, popup)) => {
                    this.children(menus.into_iter().enumerate().map(|(index, menu)| {
                        let popup = (open == index).then(|| popup.clone());
                        title(index, menu.title, popup, &bar, &palette, window)
                    }))
                }
            })
    }
}

/// A title of the bar, with its menu under it while that is the open one.
fn title(
    index: usize,
    title: &'static str,
    popup: Option<Entity<PopupMenu>>,
    bar: &Entity<Bar>,
    palette: &Entity<PaletteHost>,
    window: &Window,
) -> impl IntoElement {
    div()
        .id(("menu-title", index))
        .on_hover(window.listener_for(bar, {
            let palette = palette.clone();
            move |bar, hovered: &bool, window, cx| {
                if *hovered && bar.open.is_some() && !bar.is_open(index) {
                    bar.show(index, &palette, window, cx);
                }
            }
        }))
        .child(on_press(
            Button::new(SharedString::from(format!("menu-{title}")))
                .label(title)
                .ghost()
                .small()
                .open(popup.is_some()),
            bar,
            window,
            {
                let palette = palette.clone();
                move |bar, window, cx| bar.toggle(index, &palette, window, cx)
            },
        ))
        .children(popup.map(|popup| {
            deferred(
                anchored()
                    .snap_to_window_with_margin(px(8.))
                    .child(div().occlude().top_1().child(popup)),
            )
            .with_priority(POPUP_PRIORITY)
        }))
}

/// `button`, doing `press` as soon as the mouse goes down on it, or on the keyboard's
/// press. The focus stays where it is until a menu takes it.
fn on_press(
    button: Button,
    bar: &Entity<Bar>,
    window: &Window,
    press: impl Fn(&mut Bar, &mut Window, &mut Context<Bar>) + 'static,
) -> Button {
    let press = Rc::new(press);
    button
        .on_mouse_down(
            MouseButton::Left,
            window.listener_for(bar, {
                let press = press.clone();
                move |bar, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    press(bar, window, cx);
                }
            }),
        )
        .on_click(
            window.listener_for(bar, move |bar, event: &ClickEvent, window, cx| {
                // The mouse's press has been handled.
                if !matches!(event, ClickEvent::Mouse(_)) {
                    press(bar, window, cx);
                }
            }),
        )
}

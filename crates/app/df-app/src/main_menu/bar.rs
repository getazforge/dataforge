//! The titles and the one menu that is open under them. The bar holds that state
//! itself, as gpui-kit's dropdown does not let another control say which menu is
//! open.

use df_core::commands::{self, Menu};
use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex};
use gpui_kit::*;

use super::items;
use crate::palette::PaletteHost;

pub fn main_menu(palette: &Entity<PaletteHost>) -> impl IntoElement {
    MainMenu {
        palette: palette.clone(),
    }
}

#[derive(IntoElement)]
struct MainMenu {
    palette: Entity<PaletteHost>,
}

#[derive(Default)]
struct Bar {
    open: Option<OpenMenu>,
}

struct OpenMenu {
    index: usize,
    popup: Entity<PopupMenu>,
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
        let popup = PopupMenu::build(window, cx, |popup, window, cx| {
            items::fill(popup, &menu, palette, window, cx)
        });
        // Escape, a press outside and a chosen item all dismiss the menu.
        let dismissed = cx.subscribe_in(&popup, window, |bar, _, _: &DismissEvent, window, cx| {
            bar.close(window, cx);
        });
        popup.focus_handle(cx).focus(window, cx);
        self.open = Some(OpenMenu {
            index,
            popup,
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
}

impl RenderOnce for MainMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bar = window.use_keyed_state("main-menu-bar", cx, |_, _| Bar::default());
        let menus = commands::main_menu();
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
            .px_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(menus.into_iter().enumerate().map(|(index, menu)| {
                let popup = open
                    .as_ref()
                    .filter(|(open, _)| *open == index)
                    .map(|(_, popup)| popup.clone());
                title(index, menu.title, popup, &bar, &palette, window)
            }))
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
        .child(
            Button::new(SharedString::from(format!("menu-{title}")))
                .label(title)
                .ghost()
                .small()
                .open(popup.is_some())
                .on_mouse_down(
                    MouseButton::Left,
                    window.listener_for(bar, {
                        let palette = palette.clone();
                        move |bar, _, window, cx| {
                            // The focus stays where it is until the menu takes it.
                            window.prevent_default();
                            cx.stop_propagation();
                            bar.toggle(index, &palette, window, cx);
                        }
                    }),
                )
                // The keyboard's press; the mouse's has been handled.
                .on_click(window.listener_for(bar, {
                    let palette = palette.clone();
                    move |bar, event: &ClickEvent, window, cx| {
                        if !matches!(event, ClickEvent::Mouse(_)) {
                            bar.toggle(index, &palette, window, cx);
                        }
                    }
                })),
        )
        .children(popup.map(|popup| {
            deferred(
                anchored()
                    .snap_to_window_with_margin(px(8.))
                    .child(div().occlude().top_1().child(popup)),
            )
            .with_priority(POPUP_PRIORITY)
        }))
}

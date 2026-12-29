//! The dialect of a text that no data source gives one, to be changed for another.

use df_sql::Dialect;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::*;

use super::StatusLine;

impl StatusLine {
    pub(super) fn dialect(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let console = self.editors.read(cx).active_console()?;
        let panel = console.read(cx);
        let current = panel.dialect().filter(|_| panel.is_unbound())?;
        let console = console.downgrade();
        let button = Button::new("dialect")
            .label(current.to_string())
            .tooltip("Dialect")
            .ghost()
            .xsmall()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                Dialect::ALL.into_iter().fold(menu, |menu, dialect| {
                    let console = console.clone();
                    let item = PopupMenuItem::new(dialect.to_string())
                        .checked(dialect == current)
                        .on_click(move |_, _, cx| {
                            // A console closed meanwhile has no text to read otherwise.
                            let _ = console
                                .update(cx, |console, cx| console.choose_dialect(dialect, cx));
                        });
                    menu.item(item)
                })
            });
        Some(button)
    }
}

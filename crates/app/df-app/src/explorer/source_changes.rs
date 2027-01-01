//! What the menu of a data source changes of what is saved: adding one, its name, its
//! colour, a copy of it, and removing it. Whoever has the data sources window writes it.

use df_core::connection::search_engines;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

use super::folders::item;
use super::{AddDataSourceRequested, ExplorerPanel};
use crate::backend::SourceKey;
use crate::data_sources::{
    SourceChange, color_mark, color_title, colors, not_saved, removal_question,
};
use crate::engine_icon::engine_icon;
use crate::layouts::prompt::PromptView;
use crate::popup::{marked_item, menu_icon};
use crate::source_label;

/// A saved data source is to be changed at once.
pub struct SourceChangeRequested {
    pub source: SourceKey,
    pub change: SourceChange,
}

impl EventEmitter<SourceChangeRequested> for ExplorerPanel {}

/// Adds the engines a new data source can be of.
pub(super) fn new_submenu(
    menu: PopupMenu,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let icon = Some(menu_icon(Some(IconName::Plus)));
    let panel = panel.clone();
    menu.submenu_with_icon(icon, "New", window, cx, move |menu, _, _| {
        search_engines("").into_iter().fold(menu, |menu, driver| {
            let (engine, panel) = (driver.engine, panel.clone());
            let item = marked_item(driver.display_name(), move |cx| engine_icon(engine, cx));
            menu.item(item.on_click(move |_, _, cx| {
                // The explorer is gone only while the window closes.
                let _ = panel.update(cx, |_, cx| cx.emit(AddDataSourceRequested(driver)));
            }))
        })
    })
}

/// Adds the name, the copy and the colour of the source.
pub(super) fn change_items(
    menu: PopupMenu,
    source: SourceKey,
    panel: &WeakEntity<ExplorerPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let rename = item(
        "source-rename",
        "Rename…",
        IconName::TextCursorInput,
        panel,
        move |this, window, cx| this.rename_source(source, window, cx),
    );
    let duplicate = item(
        "source-duplicate",
        "Duplicate",
        IconName::CopyPlus,
        panel,
        move |_, _, cx| {
            let change = SourceChange::Duplicate;
            cx.emit(SourceChangeRequested { source, change });
        },
    );
    let icon = Some(menu_icon(Some(IconName::Palette)));
    let panel = panel.clone();
    menu.item(rename).item(duplicate).submenu_with_icon(
        icon,
        "Color",
        window,
        cx,
        move |menu, _, cx| {
            let Some(name) = panel
                .upgrade()
                .and_then(|panel| panel.read(cx).name_of(source))
            else {
                return menu;
            };
            let current = source_label::of(&name, cx).color;
            colors().fold(menu, |menu, color| {
                let item = marked_item(color_title(color), move |cx| color_mark(color, cx));
                let panel = panel.clone();
                menu.item(item.checked(color == current).on_click(move |_, _, cx| {
                    let change = SourceChange::Color(color);
                    // The explorer is gone only while the window closes.
                    let _ = panel.update(cx, |_, cx| {
                        cx.emit(SourceChangeRequested { source, change });
                    });
                }))
            })
        },
    )
}

/// Adds removing the source.
pub(super) fn remove_item(
    menu: PopupMenu,
    source: SourceKey,
    panel: &WeakEntity<ExplorerPanel>,
) -> PopupMenu {
    menu.item(item(
        "source-remove",
        "Remove…",
        IconName::Trash,
        panel,
        move |this, window, cx| this.remove_source(source, window, cx),
    ))
}

impl ExplorerPanel {
    fn name_of(&self, source: SourceKey) -> Option<String> {
        Some(self.root(source)?.backend.source_name())
    }

    fn rename_source(&mut self, source: SourceKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.name_of(source) else {
            return;
        };
        let ask = ("Rename data source", "Rename");
        self.ask(ask, &current, window, cx, move |this, typed, cx| {
            let change = SourceChange::Rename(typed.to_owned());
            // Without one it has been removed meanwhile.
            if let Some(name) = this.name_of(source) {
                change.check(&name, this.sources.read(cx))?;
                cx.emit(SourceChangeRequested { source, change });
            }
            Ok::<_, String>(())
        });
    }

    fn remove_source(&mut self, source: SourceKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.name_of(source) else {
            return;
        };
        let question = match removal_question(&name, self.sources.read(cx)) {
            Ok(question) => question,
            Err(error) => return not_saved(error, cx),
        };
        let view = cx.new(|_| PromptView::confirm(question, "Delete"));
        self.prompt("Remove data source", &view, window, cx, move |_, _, cx| {
            let change = SourceChange::Remove;
            cx.emit(SourceChangeRequested { source, change });
            Ok::<_, String>(())
        });
    }
}

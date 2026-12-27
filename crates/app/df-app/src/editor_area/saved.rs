//! The consoles as saved tabs, and back.

use df_core::workspace::{Caret, SavedTab};
use gpui_kit::component::input::Position;
use gpui_kit::*;

use super::EditorArea;
use crate::console::{ConsolePanel, Script};

impl EditorArea {
    /// Opens a console per saved tab, in order, and shows the first; nothing runs. No
    /// saved tabs at all (`None`), like an empty list, is one empty console.
    pub fn open_saved(
        &mut self,
        tabs: Option<Vec<SavedTab>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut tabs) = tabs else {
            self.open_console(window, cx);
            return;
        };
        if tabs.is_empty() {
            tabs.push(SavedTab {
                data_source: self.backend.source_name(),
                text: String::new(),
                caret: Caret { line: 1, column: 1 },
            });
        }
        let numbers: Vec<_> = tabs
            .into_iter()
            .map(|tab| self.open_tab(None, tab, window, cx))
            .collect();
        let Some(&first) = numbers.first() else {
            return;
        };
        if let Some(id) = self.panel_id(first) {
            self.dock_area
                .update(cx, |area, cx| area.select_panel(id, window, cx));
        }
        self.focus(first, window, cx);
    }

    /// Adds a console holding what `tab` saved, under `title` when it is given one.
    pub(super) fn open_tab(
        &mut self,
        title: Option<SharedString>,
        tab: SavedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let script = Script {
            title,
            text: tab.text,
        };
        let number = self.add(Some(script), window, cx);
        let Some(console) = self.consoles.get(&number) else {
            return number;
        };
        // Saved carets count from one, the editor from zero; it clamps the column.
        let index = |from_one: usize| u32::try_from(from_one.saturating_sub(1)).unwrap_or(u32::MAX);
        let caret = Position::new(index(tab.caret.line), index(tab.caret.column));
        console.panel.update(cx, |panel, cx| {
            // A tab saved while there was no data source takes the active one.
            if !tab.data_source.is_empty() {
                panel.bind(tab.data_source);
            }
            panel.editor().update(cx, |editor, cx| {
                editor.set_cursor_position(caret, window, cx);
            });
        });
        number
    }

    /// The open consoles in the order of their tabs, group after group.
    pub fn saved_tabs(&self, cx: &App) -> Vec<SavedTab> {
        self.groups(cx)
            .into_iter()
            .flat_map(|group| group.tabs)
            .filter_map(|id| self.consoles.get(&self.number_of(id)?))
            .map(|console| saved_tab(console.panel.read(cx), cx))
            .collect()
    }
}

pub(super) fn saved_tab(panel: &ConsolePanel, cx: &App) -> SavedTab {
    let editor = panel.editor().read(cx);
    let position = editor.cursor_position();
    SavedTab {
        data_source: panel.data_source().to_owned(),
        text: editor.value().to_string(),
        caret: Caret {
            line: position.line as usize + 1,
            column: position.character as usize + 1,
        },
    }
}

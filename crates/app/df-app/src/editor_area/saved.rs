//! The consoles as saved tabs, and back.

use df_core::workspace::{Caret, OpenTab, SavedTab};
use gpui_kit::component::input::Position;
use gpui_kit::*;

use super::files::OpenFile;
use super::{Console, EditorArea};
use crate::console::Script;

impl EditorArea {
    /// Opens a console per saved tab, in order, and shows the first; nothing runs. No
    /// saved tabs at all (`None`), like an empty list, is one empty console.
    pub fn open_saved(
        &mut self,
        tabs: Option<Vec<OpenTab>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut tabs) = tabs else {
            self.open_console(window, cx);
            return;
        };
        if tabs.is_empty() {
            tabs.push(OpenTab::from(SavedTab {
                // The first one.
                data_source: String::new(),
                text: String::new(),
                caret: Caret { line: 1, column: 1 },
            }));
        }
        let numbers: Vec<_> = tabs
            .into_iter()
            .map(|tab| self.open_tab(tab, window, cx))
            .collect();
        let Some(&first) = numbers.first() else {
            return;
        };
        if let Some(id) = self.panel_id(first, cx) {
            self.dock_area
                .update(cx, |area, cx| area.select_panel(id, window, cx));
        }
        self.focus(first, window, cx);
    }

    /// Adds a console holding what `open` saved. A tab with a query file takes the file's
    /// text and name, unless it cannot be read.
    pub(super) fn open_tab(
        &mut self,
        open: OpenTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let OpenTab {
            tab,
            title,
            file,
            dialect,
        } = open;
        let read = file.zip(self.files.as_ref()).and_then(|(file, store)| {
            let text = store.read(&file).ok()?;
            Some((file, text))
        });
        let (title, text, file) = match read {
            Some((file, text)) => {
                let title = SharedString::from(file.name().to_owned());
                (Some(title), text.clone(), Some(OpenFile::new(file, text)))
            }
            None => (title.map(SharedString::from), tab.text, None),
        };
        let source = self.sources.read(cx).named(&tab.data_source);
        let number = self.add(Some(Script { title, text }), source, window, cx);
        let Some(console) = self.consoles.get_mut(&number) else {
            return number;
        };
        console.file = file;
        // Saved carets count from one, the editor from zero; it clamps the column.
        let index = |from_one: usize| u32::try_from(from_one.saturating_sub(1)).unwrap_or(u32::MAX);
        let caret = Position::new(index(tab.caret.line), index(tab.caret.column));
        console.panel.update(cx, |panel, cx| {
            if let Some(dialect) = dialect {
                panel.choose_dialect(dialect, cx);
            }
            panel.editor().update(cx, |editor, cx| {
                editor.set_cursor_position(caret, window, cx);
            });
        });
        number
    }

    /// The open consoles in the order of their tabs, group after group.
    pub fn open_tabs(&self, cx: &App) -> Vec<OpenTab> {
        self.numbers(cx)
            .iter()
            .filter_map(|number| self.consoles.get(number))
            .map(|console| console.saved(cx))
            .collect()
    }

    /// Their numbers, in the same order. One with two tabs is where its first tab is.
    pub(super) fn numbers(&self, cx: &App) -> Vec<u64> {
        let tabs = self.groups(cx).into_iter().flat_map(|group| group.tabs);
        let mut numbers = Vec::new();
        for number in tabs.filter_map(|id| self.number_of(id)) {
            if !numbers.contains(&number) {
                numbers.push(number);
            }
        }
        numbers
    }

    /// [`Self::open_tabs`] without their query files.
    #[cfg(test)]
    pub fn saved_tabs(&self, cx: &App) -> Vec<SavedTab> {
        let tabs = self.open_tabs(cx);
        tabs.into_iter().map(|open| open.tab).collect()
    }
}

impl Console {
    /// The console as a saved tab. One whose text could not be saved to its query file
    /// goes without the file, whose text would otherwise replace it.
    pub(super) fn saved(&self, cx: &App) -> OpenTab {
        let panel = self.panel.read(cx);
        let editor = panel.editor().read(cx);
        let position = editor.cursor_position();
        let text = editor.value().to_string();
        let file = self.file.as_ref().filter(|open| open.holds(&text));
        // The file says the name of a tab that edits one.
        let title = panel.given_name().filter(|_| self.file.is_none());
        OpenTab {
            title: title.map(ToString::to_string),
            file: file.map(|open| open.file().clone()),
            dialect: panel.chosen_dialect(),
            tab: SavedTab {
                data_source: panel.backend().source_name(),
                text,
                caret: Caret {
                    line: position.line as usize + 1,
                    column: position.character as usize + 1,
                },
            },
        }
    }
}

//! The tabs closed in this session, last first to come back.

use df_core::workspace::OpenTab;
use gpui_kit::*;

use super::EditorArea;
use crate::{data_sources, settings_page};

/// How many closed tabs are remembered.
const KEPT: usize = 20;

pub(super) enum ClosedTab {
    Console { title: SharedString, saved: OpenTab },
    Settings,
    DataSources,
}

impl EditorArea {
    pub(super) fn remember_console(&mut self, number: u64, cx: &App) {
        let Some(console) = self.consoles.get(&number) else {
            return;
        };
        let panel = console.panel.read(cx);
        self.remember(ClosedTab::Console {
            title: panel.name(),
            saved: console.saved(cx),
        });
    }

    /// Remembers a tab that is not a console, by its panel's name.
    pub(super) fn remember_tab(&mut self, panel_name: &str) {
        match panel_name {
            settings_page::PANEL_NAME => self.remember(ClosedTab::Settings),
            data_sources::PANEL_NAME => self.remember(ClosedTab::DataSources),
            _ => {}
        }
    }

    fn remember(&mut self, tab: ClosedTab) {
        if self.closed.len() == KEPT {
            self.closed.remove(0);
        }
        self.closed.push(tab);
    }

    pub(super) fn can_reopen(&self) -> bool {
        self.last_reopenable().is_some()
    }

    /// The settings or data sources tab opened again meanwhile has nothing to bring
    /// back.
    fn last_reopenable(&self) -> Option<usize> {
        self.closed.iter().rposition(|tab| match tab {
            ClosedTab::Console { .. } => true,
            ClosedTab::Settings => self.settings_tab.is_none(),
            ClosedTab::DataSources => self.data_sources.is_none(),
        })
    }

    /// A console comes back with its name, text, caret and data source, on a session
    /// of its own, and one that edited a query file edits it again.
    pub(super) fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.last_reopenable() else {
            return;
        };
        match self.closed.remove(index) {
            ClosedTab::Console { title, saved } => {
                // Its file may have been opened again meanwhile.
                let open = saved.file.as_ref().and_then(|file| self.console_of(file));
                if let Some(number) = open {
                    return self.show_console(number, window, cx);
                }
                let number = self.open_tab(Some(title), saved, window, cx);
                self.focus(number, window, cx);
            }
            ClosedTab::Settings => self.open_settings(window, cx),
            ClosedTab::DataSources => self.open_data_sources(window, cx),
        }
    }
}

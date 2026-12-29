//! The settings tab: the pages of the settings table on the left, the chosen page's
//! settings on the right. A change is saved at once.

#[cfg(test)]
mod tests;
mod view;

use std::path::{Path, PathBuf};

use df_core::settings::settings;
use df_core::{Settings, SettingsStore};
use gpui_kit::component::ThemeMode;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::*;

use crate::theme;
pub use view::PANEL_NAME;

/// The page of what only the app has settings for.
const APPEARANCE: &str = "Appearance";
const THEME: &str = "Theme";

const NO_FOLDER: &str = "No configuration folder: can't save";

/// The close button of the tab was clicked.
pub struct CloseRequested;

/// The settings as now saved.
pub struct SettingsChanged(pub Settings);

pub struct SettingsPanel {
    /// Its tab is the one its group shows.
    shown: bool,
    /// Without a configuration folder nothing can be saved.
    store: Option<SettingsStore>,
    config_dir: Option<PathBuf>,
    settings: Settings,
    page: &'static str,
    search: Entity<InputState>,
    save_error: Option<SharedString>,
    focus_handle: FocusHandle,
    _search_events: Subscription,
}

impl SettingsPanel {
    pub fn new(
        config_dir: Option<&Path>,
        settings_now: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let search_events = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.searched(cx);
            }
        });
        Self {
            shown: false,
            store: config_dir.map(SettingsStore::new),
            config_dir: config_dir.map(Path::to_owned),
            settings: settings_now,
            page: pages("").first().copied().unwrap_or(APPEARANCE),
            search,
            save_error: None,
            focus_handle: cx.focus_handle(),
            _search_events: search_events,
        }
    }

    /// The pages listed now.
    fn found(&self, cx: &App) -> Vec<&'static str> {
        pages(&self.search.read(cx).value())
    }

    /// Shows the first page found, unless the one shown is among them.
    fn searched(&mut self, cx: &mut Context<Self>) {
        let found = self.found(cx);
        if let Some(first) = found.first()
            && !found.contains(&self.page)
        {
            self.page = first;
        }
        cx.notify();
    }

    fn clear_search(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        cx.notify();
    }

    /// Saves the setting switched; when that fails it stays as it was, and why shows.
    fn switch(&mut self, key: &str, on: bool, cx: &mut Context<Self>) {
        let mut changed = self.settings;
        changed.set(key, on);
        let saved = match &self.store {
            Some(store) => store.save(&changed).map_err(|error| error.to_string()),
            None => Err(NO_FOLDER.to_owned()),
        };
        match saved {
            Ok(()) => {
                self.settings = changed;
                self.save_error = None;
                cx.emit(SettingsChanged(changed));
            }
            Err(error) => self.save_error = Some(error.into()),
        }
        cx.notify();
    }

    /// Shows the app in `mode` once that is saved, or why it is not.
    fn choose_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        let chosen = match &self.config_dir {
            Some(folder) => theme::choose(mode, folder, cx).map_err(|error| error.to_string()),
            None => Err(NO_FOLDER.to_owned()),
        };
        self.save_error = chosen.err().map(SharedString::from);
        cx.notify();
    }
}

/// The pages whose name, or the label of one of whose settings, contains `query`,
/// ignoring case. An empty query finds every page.
fn pages(query: &str) -> Vec<&'static str> {
    let query = query.trim().to_lowercase();
    let labels = settings()
        .iter()
        .map(|setting| (setting.page, setting.label))
        .chain([(APPEARANCE, THEME)]);
    let mut pages = Vec::new();
    for (page, label) in labels {
        let found = [page, label]
            .iter()
            .any(|text| text.to_lowercase().contains(&query));
        if found && !pages.contains(&page) {
            pages.push(page);
        }
    }
    pages
}

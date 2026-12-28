//! The settings tab: the pages of the settings table on the left, the chosen page's
//! settings on the right. A change is saved at once.

#[cfg(test)]
mod tests;
mod view;

use std::path::{Path, PathBuf};

use df_core::settings::settings;
use df_core::{Settings, SettingsStore};
use gpui_kit::component::ThemeMode;
use gpui_kit::*;

use crate::theme;
pub use view::PANEL_NAME;

/// The page of what only the app has settings for.
const APPEARANCE: &str = "Appearance";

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
    save_error: Option<SharedString>,
    focus_handle: FocusHandle,
}

impl SettingsPanel {
    pub fn new(config_dir: Option<&Path>, settings_now: Settings, cx: &mut Context<Self>) -> Self {
        Self {
            shown: false,
            store: config_dir.map(SettingsStore::new),
            config_dir: config_dir.map(Path::to_owned),
            settings: settings_now,
            page: settings().first().map_or("", |setting| setting.page),
            save_error: None,
            focus_handle: cx.focus_handle(),
        }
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

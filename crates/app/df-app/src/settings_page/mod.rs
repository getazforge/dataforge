//! The settings tab: the pages of the settings table on the left, the chosen page's
//! settings on the right. A change is saved at once.

#[cfg(test)]
mod tests;
mod view;

use std::path::Path;

use df_core::settings::settings;
use df_core::{Settings, SettingsStore};
use gpui_kit::*;

pub use view::PANEL_NAME;

/// The close button of the tab was clicked.
pub struct CloseRequested;

/// The settings as now saved.
pub struct SettingsChanged(pub Settings);

pub struct SettingsPanel {
    /// Without a configuration folder nothing can be saved.
    store: Option<SettingsStore>,
    settings: Settings,
    page: &'static str,
    save_error: Option<SharedString>,
    focus_handle: FocusHandle,
}

impl SettingsPanel {
    pub fn new(config_dir: Option<&Path>, settings_now: Settings, cx: &mut Context<Self>) -> Self {
        Self {
            store: config_dir.map(SettingsStore::new),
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
            None => Err("No configuration folder: can't save".to_owned()),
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
}

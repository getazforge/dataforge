//! The settings window.

use gpui_kit::*;

use super::tool_window::ToolWindow;
use super::{CloseRequested, Windows};
use crate::settings_page::{SettingsPanel, StorageChanged};

impl Windows {
    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.settings.as_mut().filter(|window| !window.lost) {
            return window.show(cx);
        }
        let store = self.sources.read(cx).store().cloned();
        self.settings = Some(ToolWindow::open(
            |windows| windows.settings.as_mut(),
            0,
            |window, cx| cx.new(|cx| SettingsPanel::new(store, window, cx)),
            |panel, _, cx| {
                vec![
                    // A change is saved as it is made: there is nothing to ask.
                    cx.subscribe(panel, |this, _, _: &CloseRequested, cx| {
                        if let Some(window) = this.settings.take() {
                            window.close(this.config_dir.as_deref(), cx);
                        }
                    }),
                    cx.subscribe(panel, |this, _, changed: &StorageChanged, cx| {
                        this.storage_changed(changed, cx);
                    }),
                ]
            },
            self.config_dir.as_deref(),
            cx,
        ));
    }

    #[cfg(test)]
    pub fn settings(&self) -> Option<&Entity<SettingsPanel>> {
        self.settings.as_ref()?.view()
    }
}

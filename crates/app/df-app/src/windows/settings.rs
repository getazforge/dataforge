//! The settings window.

use gpui_kit::*;

use super::tool_window::ToolWindow;
use super::{CloseRequested, Windows};
use crate::settings_page::{SettingsPanel, StorageChanged};

impl Windows {
    /// Shows the window on `page`, or on the one it had.
    pub fn open_settings(&mut self, page: Option<&'static str>, cx: &mut Context<Self>) {
        let open = self.settings.take().filter(|window| !window.lost);
        let mut window = open.unwrap_or_else(|| self.new_settings(cx));
        window.show(cx);
        if let Some(page) = page {
            window.when_open(
                move |panel, window, cx| {
                    panel.update(cx, |panel, cx| panel.show_page(page, window, cx));
                },
                cx,
            );
        }
        self.settings = Some(window);
    }

    fn new_settings(&self, cx: &mut Context<Self>) -> ToolWindow<SettingsPanel> {
        let store = self.sources.read(cx).store().cloned();
        ToolWindow::open(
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
        )
    }

    #[cfg(test)]
    pub fn settings(&self) -> Option<&Entity<SettingsPanel>> {
        self.settings.as_ref()?.view()
    }
}

//! The settings tab: one at most, among the consoles and never saved with them.

use gpui_kit::component::dock::{PanelId, panel_handle, register_panel};
use gpui_kit::*;

use super::EditorArea;
use crate::settings_page::{CloseRequested, PANEL_NAME, SettingsPanel, StorageChanged};

pub(super) struct Tab {
    panel: Entity<SettingsPanel>,
    _subscriptions: [Subscription; 3],
}

impl EditorArea {
    /// Shows the settings tab, opening it in the active group when there is none.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.settings_panel(window, cx);
        self.show_tab(&panel, window, cx);
    }

    #[cfg(test)]
    pub fn settings_tab(&self) -> Option<&Entity<SettingsPanel>> {
        self.settings_tab.as_ref().map(|tab| &tab.panel)
    }

    /// Lets a layout being loaded find the tab.
    pub(super) fn register_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The registry outlives the load, and must not keep the panel alive.
        let panel = self.settings_panel(window, cx).downgrade();
        register_panel(cx, PANEL_NAME, move |_, _, _| {
            #[expect(
                clippy::expect_used,
                reason = "`settings_tab` holds the panel while the area loads"
            )]
            let panel = panel.upgrade().expect("the tab is open");
            panel_handle(panel)
        });
    }

    /// The tab's panel, made when there is none.
    fn settings_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SettingsPanel> {
        if let Some(tab) = &self.settings_tab {
            return tab.panel.clone();
        }
        let store = self.sources.read(cx).store().cloned();
        let panel = cx.new(|cx| SettingsPanel::new(store, window, cx));
        let focus_handle = panel.focus_handle(cx);
        let id = PanelId::from(panel.entity_id());
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, move |this, _, cx| {
                this.leave_hidden_console(id, cx)
            }),
            cx.subscribe_in(
                &panel,
                window,
                |this, _, changed: &StorageChanged, window, cx| {
                    this.storage_changed(changed, window, cx);
                },
            ),
            cx.subscribe_in(&panel, window, |this, _, _: &CloseRequested, window, cx| {
                if let Some(tab) = this.settings_tab.take() {
                    this.undock_tab(tab.panel, window, cx);
                }
            }),
        ];
        self.settings_tab = Some(Tab {
            panel: panel.clone(),
            _subscriptions: subscriptions,
        });
        panel
    }
}

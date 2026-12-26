//! The data sources tab: one at most, among the consoles and never saved with them.
//! With unsaved changes, closing it or the window first asks what to do with them.

use std::rc::Rc;
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
use forge_secrets::SecretStore;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::dock::{PanelId, panel_handle, register_panel};
use gpui_kit::component::{Disableable, WindowExt, h_flex};
use gpui_kit::*;

use super::EditorArea;
use crate::data_sources::{CloseRequested, DataSourcesPanel, PANEL_NAME};

/// What follows Discard, or an Apply that wrote everything.
type Then = Rc<dyn Fn(&mut Window, &mut App)>;

pub(super) struct Tab {
    panel: Entity<DataSourcesPanel>,
    /// The dialog about unsaved changes opened last, which may be closed by now.
    dialog: Option<DialogId>,
    _subscriptions: [Subscription; 2],
}

impl EditorArea {
    /// Shows the data sources tab, opening it in the active group when there is none.
    pub fn open_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.data_sources_panel(window, cx);
        if !self.is_docked(&panel, cx) {
            self.dock_tab(panel.clone(), window, cx);
        }
        self.show(&panel, window, cx);
    }

    /// The store the tab is to be opened on.
    #[cfg(test)]
    pub fn set_secret_store(&mut self, secrets: Arc<dyn SecretStore>) {
        self.secrets = secrets;
    }

    #[cfg(test)]
    pub fn data_sources(&self) -> Option<&Entity<DataSourcesPanel>> {
        self.data_sources.as_ref().map(|tab| &tab.panel)
    }

    /// Lets a layout being loaded find the tab.
    pub(super) fn register_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The registry outlives the load, and must not keep the panel alive.
        let panel = self.data_sources_panel(window, cx).downgrade();
        register_panel(cx, PANEL_NAME, move |_, _, _| {
            #[expect(
                clippy::expect_used,
                reason = "`data_sources` holds the panel while the area loads"
            )]
            let panel = panel.upgrade().expect("the tab is open");
            panel_handle(panel)
        });
    }

    /// The tab's panel, loaded from disk when there is none.
    fn data_sources_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DataSourcesPanel> {
        if let Some(tab) = &self.data_sources {
            return tab.panel.clone();
        }
        let config_dir = self.config_dir.as_deref();
        let secrets = self.secrets.clone();
        let panel = cx.new(|cx| DataSourcesPanel::new(config_dir, secrets, window, cx));
        let focus_handle = panel.focus_handle(cx);
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, |this, _, cx| {
                this.leave_hidden_console(cx)
            }),
            cx.subscribe_in(&panel, window, |this, _, _: &CloseRequested, window, cx| {
                this.close_data_sources(window, cx)
            }),
        ];
        self.data_sources = Some(Tab {
            panel: panel.clone(),
            dialog: None,
            _subscriptions: subscriptions,
        });
        panel
    }

    /// The tab covers the consoles of its group, and a console out of sight must not
    /// be the one that runs.
    fn leave_hidden_console(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = &self.data_sources else {
            return;
        };
        let id = PanelId::from(tab.panel.entity_id());
        if self
            .active_group(cx)
            .is_some_and(|group| group.tabs.contains(&id))
        {
            self.activate(None, cx);
        }
    }

    fn is_docked(&self, panel: &Entity<DataSourcesPanel>, cx: &App) -> bool {
        let id = PanelId::from(panel.entity_id());
        self.groups(cx).iter().any(|group| group.tabs.contains(&id))
    }

    fn show(
        &mut self,
        panel: &Entity<DataSourcesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            area.select_panel(id, window, cx);
        });
        panel.focus_handle(cx).focus(window, cx);
        // Also here: a tab just opened is not listening to its focus yet.
        self.leave_hidden_console(cx);
    }

    /// Closes the tab, asking first when it has unsaved changes.
    fn close_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_unsaved_sources(cx) {
            self.remove_data_sources(window, cx);
            return;
        }
        let editors = cx.entity();
        let remove = move |window: &mut Window, cx: &mut App| {
            editors.update(cx, |editors, cx| editors.remove_data_sources(window, cx));
        };
        self.ask_about_unsaved_sources(Rc::new(remove), window, cx);
    }

    /// Whether the window may close now. With unsaved data sources it may not: that is
    /// asked about first, and `close` runs when the answer lets the window go.
    pub fn may_close_window(
        &mut self,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_unsaved_sources(cx) {
            return true;
        }
        self.ask_about_unsaved_sources(Rc::new(close), window, cx);
        false
    }

    fn has_unsaved_sources(&self, cx: &App) -> bool {
        self.data_sources
            .as_ref()
            .is_some_and(|tab| tab.panel.read(cx).has_unsaved_changes())
    }

    /// Asks whether to drop or write the unsaved changes, then goes on with `then`;
    /// Cancel leaves everything as it is.
    fn ask_about_unsaved_sources(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editors = cx.entity();
        let Some(tab) = &mut self.data_sources else {
            return;
        };
        // The last request is the one answered: two dialogs would ask the same twice.
        if let Some(dialog) = tab.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
        let panel = tab.panel.clone();
        tab.dialog = Some(window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Unsaved data sources")
                .close_button(false)
                .overlay_closable(false)
                // Enter writes nothing: the answer takes a click.
                .on_ok(|_, _, _| false)
                .child(answers(&editors, panel.read(cx).can_apply(), then.clone()))
        }));
    }

    /// Writes the changes; when that fails the tab is shown, saying why.
    fn apply_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tab) = &self.data_sources else {
            return false;
        };
        let panel = tab.panel.clone();
        let applied = panel.update(cx, |panel, cx| panel.apply(window, cx));
        if !applied {
            self.show(&panel, window, cx);
        }
        applied
    }

    fn remove_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.data_sources.take() else {
            return;
        };
        let id = PanelId::from(tab.panel.entity_id());
        let group = self.groups(cx).into_iter().find(|g| g.tabs.contains(&id));
        self.dock_area
            .update(cx, |area, cx| area.remove_panel(tab.panel, window, cx));
        self.activate_displayed(group.map(|group| group.node), cx);
        if let Some(console) = self.active_console() {
            console.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }
}

/// The buttons of the dialog about unsaved changes. Each closes it.
fn answers(editors: &Entity<EditorArea>, can_apply: bool, then: Then) -> impl IntoElement {
    let button = |id: &'static str, label: &'static str| Button::new(id).label(label);
    let (editors, discard) = (editors.clone(), then.clone());
    h_flex()
        .justify_end()
        .gap_2()
        .child(
            button("close-sources-cancel", "Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            button("close-sources-discard", "Discard")
                .danger()
                .on_click(move |_, window, cx| {
                    // The focus the dialog gives back comes first, then `then` moves it.
                    window.close_dialog(cx);
                    // What is not applied goes with the tab, or with the window.
                    discard(window, cx);
                }),
        )
        .child(
            button("close-sources-apply", "Apply")
                .primary()
                .disabled(!can_apply)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    if editors.update(cx, |editors, cx| editors.apply_data_sources(window, cx)) {
                        then(window, cx);
                    }
                }),
        )
}

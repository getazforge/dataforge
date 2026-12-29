//! What the tabs that are not consoles share: at most one of each, docked among them.

use gpui_kit::component::dock::{Panel, PanelId};
use gpui_kit::*;

use super::EditorArea;

impl EditorArea {
    /// Puts the tab on screen, docking it in the active group when it is not docked.
    pub(super) fn show_tab<P: Panel>(
        &mut self,
        panel: &Entity<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        if !self.groups(cx).iter().any(|group| group.tabs.contains(&id)) {
            self.dock_tab(panel.clone(), window, cx);
        }
        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            area.select_panel(id, window, cx);
        });
        panel.focus_handle(cx).focus(window, cx);
        // Also here: a tab just opened is not listening to its focus yet.
        self.leave_hidden_console(id, cx);
    }

    /// The tab `id` covers the consoles of its group, and a console out of sight must
    /// not be the one that runs.
    pub(super) fn leave_hidden_console(&mut self, id: PanelId, cx: &mut Context<Self>) {
        if self
            .active_group(cx)
            .is_some_and(|group| group.tabs.contains(&id))
        {
            self.activate(None, cx);
        }
    }

    /// Takes the tab out of the dock and hands the focus to a console.
    pub(super) fn undock_tab<P: Panel>(
        &mut self,
        panel: Entity<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        let group = self.groups(cx).into_iter().find(|g| g.tabs.contains(&id));
        self.remember_tab(panel.read(cx).panel_name());
        self.dock_area
            .update(cx, |area, cx| area.remove_panel(panel, window, cx));
        self.activate_displayed(group.map(|group| group.node), cx);
        if let Some(console) = self.active_console() {
            console.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }
}

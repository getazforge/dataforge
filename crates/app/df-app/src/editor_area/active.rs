//! Which console is active: the one the output dock and the status bar follow. While a
//! diagram is active no console is, and the window is on the diagram's data source.

use gpui_kit::component::dock::{NodeId, PanelId};
use gpui_kit::*;

use super::EditorArea;

impl EditorArea {
    pub(super) fn activate(&mut self, number: Option<u64>, cx: &mut Context<Self>) {
        self.active = number;
        self.active_diagram = None;
        let output = self
            .active_console()
            .map(|console| console.read(cx).output().clone());
        self.output
            .update(cx, |panel, cx| panel.show_console(output, cx));
        cx.notify();
    }

    /// Activates the console of a tab, in the view the tab has, or its diagram.
    pub(super) fn activate_tab(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let number = self.number_of(id);
        if let Some(console) = number.and_then(|number| self.consoles.get(&number)) {
            console.look_at(id, cx);
        }
        self.activate(number, cx);
        self.active_diagram = self.diagram(id).map(|_| id);
    }

    /// Activates a console that a click on its tab uncovered, which leaves the focus
    /// where it was. The active console of another group stays the active one.
    pub(super) fn activate_uncovered(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let displayed = self.groups(cx).into_iter().any(|group| {
            group.displayed == Some(id)
                && self.active.is_none_or(|active| {
                    self.panel_id(active, cx)
                        .is_some_and(|id| group.tabs.contains(&id))
                })
        });
        if displayed && self.active.and_then(|active| self.panel_id(active, cx)) != Some(id) {
            self.activate_tab(id, cx);
        }
    }

    /// Activates the console on screen in `group`, or in the first group that shows
    /// one when that group is gone or shows none.
    pub(super) fn activate_displayed(&mut self, group: Option<NodeId>, cx: &mut Context<Self>) {
        let mut groups = self.groups(cx);
        groups.sort_by_key(|candidate| Some(candidate.node) != group);
        match groups.iter().find_map(|group| group.displayed) {
            Some(id) => self.activate_tab(id, cx),
            None => self.activate(None, cx),
        }
    }
}

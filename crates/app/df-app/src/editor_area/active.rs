//! Which console is active: the one the output dock and the status bar follow.

use gpui_kit::component::dock::NodeId;
use gpui_kit::*;

use super::EditorArea;

impl EditorArea {
    pub(super) fn activate(&mut self, number: Option<u64>, cx: &mut Context<Self>) {
        self.active = number;
        let output = self
            .active_console()
            .map(|console| console.read(cx).output().clone());
        self.output
            .update(cx, |panel, cx| panel.show_console(output, cx));
        cx.notify();
    }

    /// Activates a console that a click on its tab uncovered, which leaves the focus
    /// where it was. The active console of another group stays the active one.
    pub(super) fn activate_uncovered(&mut self, number: u64, cx: &mut Context<Self>) {
        let id = self.panel_id(number);
        let displayed = self.groups(cx).into_iter().any(|group| {
            group.displayed == id
                && self.active.is_none_or(|active| {
                    self.panel_id(active)
                        .is_some_and(|id| group.tabs.contains(&id))
                })
        });
        if displayed && self.active != Some(number) {
            self.activate(Some(number), cx);
        }
    }

    /// Activates the console on screen in `group`, or in the first group that shows
    /// one when that group is gone or shows none.
    pub(super) fn activate_displayed(&mut self, group: Option<NodeId>, cx: &mut Context<Self>) {
        let mut groups = self.groups(cx);
        groups.sort_by_key(|candidate| Some(candidate.node) != group);
        let displayed = groups
            .iter()
            .find_map(|group| self.number_of(group.displayed?));
        self.activate(displayed, cx);
    }
}

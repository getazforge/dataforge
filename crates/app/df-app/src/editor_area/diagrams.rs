//! The diagrams open as tabs beside the consoles, one per schema.

use std::rc::Rc;

use df_core::{DiagramCloseOutcome, DiscardAnswer};
use gpui_kit::component::dock::PanelId;
use gpui_kit::*;

use super::{EditorArea, ask_about_pending};
use crate::console::{CloseRequested, Displayed};
use crate::data_sources::Then;
use crate::diagram_view::DiagramPanel;
use crate::explorer::DiagramRequested;
use crate::table_designer::TableApplied;

pub(super) struct DiagramTab {
    panel: Entity<DiagramPanel>,
    _subscriptions: [Subscription; 4],
}

impl DiagramTab {
    fn id(&self) -> PanelId {
        PanelId::from(self.panel.entity_id())
    }
}

impl EditorArea {
    /// Opens the diagram of a schema in the active group, or shows the one it has.
    pub fn open_diagram(
        &mut self,
        requested: &DiagramRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let DiagramRequested { backend, schema } = requested;
        let mut open = self.diagrams.iter();
        if let Some(tab) = open.find(|tab| tab.panel.read(cx).is_of(backend, schema)) {
            return self.show_tab(tab.id(), window, cx);
        }
        let panel = cx.new(|cx| DiagramPanel::new(backend.clone(), schema.clone(), cx));
        let id = PanelId::from(panel.entity_id());
        let subscriptions = [
            // No console is active meanwhile: the commands would run one that is not in use.
            cx.on_focus_in(&panel.focus_handle(cx), window, move |this, _, cx| {
                this.activate_tab(id, cx)
            }),
            cx.subscribe(&panel, move |this, _, _: &Displayed, cx| {
                this.activate_uncovered(id, cx)
            }),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, _: &CloseRequested, window, cx| {
                    this.close_tab(id, window, cx);
                },
            ),
            cx.subscribe(&panel, move |this, panel, applied: &TableApplied, cx| {
                let source = panel.read(cx).backend().key();
                this.explorer.update(cx, |explorer, cx| {
                    explorer.list_schema(source, applied.0.clone(), cx);
                });
            }),
        ];
        self.diagrams.push(DiagramTab {
            panel: panel.clone(),
            _subscriptions: subscriptions,
        });
        self.dock_tab(panel, window, cx);
        self.focus_diagram(id, window, cx);
    }

    pub(super) fn diagram(&self, id: PanelId) -> Option<&Entity<DiagramPanel>> {
        let tab = self.diagrams.iter().find(|tab| tab.id() == id)?;
        Some(&tab.panel)
    }

    pub(super) fn focus_diagram(&self, id: PanelId, window: &mut Window, cx: &mut App) {
        if let Some(panel) = self.diagram(id) {
            panel.focus_handle(cx).focus(window, cx);
        }
    }

    /// Closes a diagram, asking first when its layout was changed. Answers whether the tab is
    /// gone at once.
    pub(super) fn close_diagram(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(question) = self.question_of(id, cx) else {
            self.remove_diagram(id, window, cx);
            return true;
        };
        let this = cx.weak_entity();
        let discard: Then = Rc::new(move |window, cx| {
            // The area is gone only with its window.
            let _ = this.update(cx, |this, cx| this.remove_diagram(id, window, cx));
        });
        ask_about_pending(question, discard, window, cx);
        false
    }

    /// What to ask before the diagram closes, if it would lose something.
    fn question_of(&self, id: PanelId, cx: &mut App) -> Option<&'static str> {
        let panel = self.diagram(id)?.clone();
        match panel.update(cx, |panel, _| panel.close(None)) {
            DiagramCloseOutcome::NeedsAnswer(prompt) => Some(prompt.question),
            DiagramCloseOutcome::Closed | DiagramCloseOutcome::StayedOpen => None,
        }
    }

    /// The first diagram that would lose something, and what to ask about it.
    pub(super) fn moved_diagram(&self, cx: &mut App) -> Option<(PanelId, &'static str)> {
        let mut ids = self.diagrams.iter().map(DiagramTab::id);
        ids.find_map(|id| Some((id, self.question_of(id, cx)?)))
    }

    /// Closes the diagram, whatever it loses.
    pub(super) fn remove_diagram(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.diagrams.iter().position(|tab| tab.id() == id) else {
            return;
        };
        let group = self.groups(cx).into_iter().find(|g| g.tabs.contains(&id));
        let DiagramTab { panel, .. } = self.diagrams.remove(at);
        panel.update(cx, |panel, _| panel.close(Some(DiscardAnswer::Discard)));
        self.dock_area
            .update(cx, |area, cx| area.remove_panel(panel, window, cx));
        if self.active_diagram == Some(id) {
            self.activate_displayed(group.map(|group| group.node), cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn diagrams(&self) -> Vec<Entity<DiagramPanel>> {
        self.diagrams.iter().map(|tab| tab.panel.clone()).collect()
    }
}

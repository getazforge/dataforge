//! The table designer tabs, among the consoles and never saved with them. One with
//! changes asks before it closes.

use std::rc::Rc;

use gpui_kit::component::dock::PanelId;
use gpui_kit::*;

use super::EditorArea;
use super::closing_window::ask_about_pending;
use crate::explorer::DesignerRequested;
use crate::table_designer::{DesignerEvent, TableDesigner, Target};

pub(super) struct Tab {
    panel: Entity<TableDesigner>,
    _subscriptions: [Subscription; 2],
}

fn id_of(panel: &Entity<TableDesigner>) -> PanelId {
    PanelId::from(panel.entity_id())
}

impl EditorArea {
    /// Opens the designer asked for as a tab of the active group. A table already open
    /// in one is shown there.
    pub fn open_designer(
        &mut self,
        requested: &DesignerRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let DesignerRequested {
            backend,
            schema,
            target,
        } = requested;
        let open = self
            .designers
            .iter()
            .find(|tab| tab.panel.read(cx).edits(backend, schema, target));
        if let Some(panel) = open.map(|tab| tab.panel.clone()) {
            self.show_designer(id_of(&panel), window, cx);
            if let Target::Table {
                add: Some(part), ..
            } = target
            {
                panel.update(cx, |panel, cx| panel.add_part(*part, window, cx));
            }
            return;
        }
        let panel =
            cx.new(|cx| TableDesigner::new(backend.clone(), schema, target.clone(), window, cx));
        let focus_handle = panel.focus_handle(cx);
        let id = id_of(&panel);
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, move |this, _, cx| {
                this.leave_hidden_console(id, cx)
            }),
            cx.subscribe_in(
                &panel,
                window,
                move |this, panel, event, window, cx| match event {
                    DesignerEvent::CloseRequested => this.close_designer(id, window, cx),
                    DesignerEvent::Applied(schema) => {
                        let source = panel.read(cx).backend().key();
                        this.explorer.update(cx, |explorer, cx| {
                            explorer.list_schema(source, schema.clone(), cx);
                        });
                        this.remove_designer(id, window, cx);
                    }
                },
            ),
        ];
        self.designers.push(Tab {
            panel: panel.clone(),
            _subscriptions: subscriptions,
        });
        self.show_tab(&panel, window, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    #[cfg(test)]
    pub fn designers(&self) -> Vec<Entity<TableDesigner>> {
        self.designers.iter().map(|tab| tab.panel.clone()).collect()
    }

    pub(super) fn designer(&self, id: PanelId) -> Option<&Entity<TableDesigner>> {
        let mut panels = self.designers.iter().map(|tab| &tab.panel);
        panels.find(|panel| id_of(panel) == id)
    }

    pub(super) fn show_designer(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.designer(id).cloned() else {
            return;
        };
        self.show_tab(&panel, window, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// The first design that closing the window would lose.
    pub(super) fn unfinished_design(&self, cx: &App) -> Option<PanelId> {
        let mut panels = self.designers.iter().map(|tab| &tab.panel);
        let found = panels.find(|panel| panel.read(cx).has_changes());
        found.map(id_of)
    }

    pub(super) fn design_question(&self, id: PanelId, cx: &App) -> SharedString {
        let name = self.designer(id).map(|panel| panel.read(cx).name());
        format!("{} has pending changes", name.unwrap_or_default()).into()
    }

    /// Closes the tab, asking first when it has changes. While its script runs it stays.
    fn close_designer(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.designer(id) else {
            return;
        };
        let panel = panel.read(cx);
        if panel.is_running() {
            return;
        }
        if !panel.has_changes() {
            return self.remove_designer(id, window, cx);
        }
        let editors = cx.entity();
        let discard = move |window: &mut Window, cx: &mut App| {
            editors.update(cx, |editors, cx| editors.remove_designer(id, window, cx));
        };
        let question = self.design_question(id, cx);
        ask_about_pending(question, Rc::new(discard), window, cx);
    }

    pub(super) fn remove_designer(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .designers
            .iter()
            .position(|tab| id_of(&tab.panel) == id);
        if let Some(at) = found {
            let tab = self.designers.remove(at);
            self.undock_tab(tab.panel, window, cx);
        }
    }
}

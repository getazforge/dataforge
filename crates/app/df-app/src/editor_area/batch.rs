//! Closing several tabs, one at a time through the way each closes alone. A tab
//! that asks first holds up the rest, and staying open drops them.

use std::collections::VecDeque;

use gpui_kit::component::WindowExt;
use gpui_kit::component::dock::PanelId;
use gpui_kit::*;

use super::EditorArea;
use crate::table_designer::DesignerEvent;
use crate::{data_sources, settings_page};

#[derive(Default)]
pub(super) struct Batch {
    queue: VecDeque<PanelId>,
    /// The tab asked to close, until it is known whether it did.
    awaiting: Option<PanelId>,
    /// Listens for the dialog that tab opened to go.
    dialog: Option<Subscription>,
}

impl EditorArea {
    pub(super) fn close_tabs(
        &mut self,
        tabs: Vec<PanelId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.batch = Batch {
            queue: tabs.into(),
            ..Batch::default()
        };
        self.close_next(window, cx);
    }

    fn close_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(id) = self.batch.queue.pop_front() {
            if self.request_close(id, window, cx) {
                self.batch.awaiting = Some(id);
                // Queued behind the event some tabs close on.
                cx.defer_in(window, Self::watch_close);
                return;
            }
        }
        // What had the keyboard may be gone with its tab.
        if let Some(number) = self.active {
            self.focus(number, window, cx);
        }
    }

    /// Asks the tab to close, as its own close button does. False when it is gone.
    fn request_close(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(number) = self.number_of(id) {
            self.close(number, window, cx);
            return true;
        }
        let area = self.dock_area.read(cx);
        let Some(view) = area.panel(id).map(|panel| panel.view()) else {
            return false;
        };
        if let Some(panel) = self.designer(id) {
            panel.update(cx, |_, cx| cx.emit(DesignerEvent::CloseRequested));
            return true;
        }
        match view.downcast::<settings_page::SettingsPanel>() {
            Ok(panel) => panel.update(cx, |_, cx| cx.emit(settings_page::CloseRequested)),
            Err(view) => {
                let Ok(panel) = view.downcast::<data_sources::DataSourcesPanel>() else {
                    return false;
                };
                panel.update(cx, |_, cx| cx.emit(data_sources::CloseRequested));
            }
        }
        true
    }

    /// Goes on at once, or once the dialog the tab asks with has gone.
    fn watch_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            self.settle(window, cx);
            return;
        }
        // A dialog takes the focus as it opens, and gives it up only as it goes.
        let Some(dialog) = window.focused(cx) else {
            return;
        };
        self.batch.dialog = Some(cx.on_focus_out(&dialog, window, |_, _, window, cx| {
            cx.defer_in(window, Self::settle);
        }));
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The focus also leaves when the window is deactivated.
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(id) = self.batch.awaiting.take() else {
            return;
        };
        self.batch.dialog = None;
        if self.groups(cx).iter().any(|group| group.tabs.contains(&id)) {
            self.batch.queue.clear();
        } else {
            self.close_next(window, cx);
        }
    }
}

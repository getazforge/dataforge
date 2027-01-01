//! Opening a copy of a console next to it.

use df_core::workspace::OpenTab;
use gpui_kit::component::dock::{InsertTarget, PanelId};
use gpui_kit::*;

use super::EditorArea;

impl EditorArea {
    /// Opens a console with the text and the data source of the one the tab `id` shows, at
    /// its right. It is a new one in all else: it has its own number and session, and edits
    /// no file.
    pub(super) fn duplicate(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(console) = self.number_of(id).and_then(|n| self.consoles.get(&n)) else {
            return;
        };
        let copy = OpenTab {
            title: None,
            file: None,
            ..console.saved(cx)
        };
        // A tab opens in the active group.
        self.show_tab(id, window, cx);
        let number = self.open_tab(copy, window, cx);
        let place = self.groups(cx).into_iter().find_map(|group| {
            let ix = group.tabs.iter().position(|tab| *tab == id)?;
            Some(InsertTarget::Tabs {
                node: group.node,
                ix: Some(ix + 1),
                activate: true,
            })
        });
        if let (Some(copy), Some(place)) = (self.panel_id(number, cx), place) {
            self.dock_area
                .update(cx, |area, cx| area.move_panel(copy, place, window, cx));
        }
        self.focus(number, window, cx);
    }
}

//! The output dock, which whatever has something to show opens.

use df_core::workspace::SavedLayout;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::*;

use super::EditorArea;
use crate::saved_tabs::docks;

const OUTPUT: DockPlacement = DockPlacement::Bottom;

impl EditorArea {
    /// Opens the dock when it is closed.
    pub fn show_output_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |area, cx| {
            // A zoomed panel covers the docks.
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(OUTPUT) {
                area.toggle_dock(OUTPUT, window, cx);
            }
        });
    }

    /// The docks to save.
    pub fn docks(&self, cx: &App) -> Option<SavedLayout> {
        docks::read(self.dock_area.read(cx))
    }
}

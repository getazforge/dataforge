//! The output dock, which whatever has something to show opens.

use df_core::workspace::SavedLayout;
use gpui_kit::*;

use super::EditorArea;
use crate::saved_tabs::docks;
use crate::tool_window::{ToolWindow, show_dock};

impl EditorArea {
    /// Opens the dock when it is closed.
    pub fn show_output_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        show_dock(&self.dock_area, ToolWindow::Output.dock(), window, cx);
    }

    /// The docks to save.
    pub fn docks(&self, cx: &App) -> Option<SavedLayout> {
        docks::read(self.dock_area.read(cx))
    }
}

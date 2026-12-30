//! The output dock follows the tabs on screen: it is hidden while none of them uses it, and
//! comes back as it was.

use df_core::workspace::SavedLayout;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::*;

use super::EditorArea;
use crate::saved_tabs::docks;

const OUTPUT: DockPlacement = DockPlacement::Bottom;

impl EditorArea {
    /// Hides the dock once every tab on screen is of a kind without output, which is any
    /// but a console, and brings it back when that ends. In between, whoever wants the dock
    /// can still open it.
    pub fn fit_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.groups(cx);
        let mut displayed = groups.iter().filter_map(|group| group.displayed).peekable();
        let unused = displayed.peek().is_some() && displayed.all(|id| self.number_of(id).is_none());
        let open = self.dock_area.read(cx).is_dock_open(OUTPUT);
        let toggle = match (unused, self.output_before) {
            (true, None) => {
                self.output_before = Some(open);
                open
            }
            (false, Some(before)) => {
                self.output_before = None;
                before && !open
            }
            _ => false,
        };
        if toggle {
            self.dock_area
                .update(cx, |area, cx| area.toggle_dock(OUTPUT, window, cx));
        }
    }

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

    /// The docks to save, with the output's as it comes back.
    pub fn docks(&self, cx: &App) -> Option<SavedLayout> {
        let mut docks = docks::read(self.dock_area.read(cx))?;
        docks.bottom.open |= self.output_before == Some(true);
        Some(docks)
    }

    /// Lays the docks out as saved; a hidden output dock comes back that way.
    pub fn apply_docks(&mut self, mut saved: SavedLayout, window: &mut Window, cx: &mut App) {
        if let Some(before) = &mut self.output_before {
            *before = std::mem::take(&mut saved.bottom.open);
        }
        docks::apply(saved, &self.dock_area, window, cx);
    }
}

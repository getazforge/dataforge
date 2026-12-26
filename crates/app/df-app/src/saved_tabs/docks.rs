//! The explorer and output docks, between the dock area and their saved form: the
//! project's, and each named layout's.

use df_core::workspace::{SavedDock, SavedDocks};
use gpui_kit::base::PANEL_MIN_SIZE;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::*;

/// How the docks are now, unless the area lacks one of them.
pub fn read(area: &DockArea) -> Option<SavedDocks> {
    let dock = |placement| {
        Some(SavedDock {
            size: f32::from(area.dock_size(placement)?),
            open: area.is_dock_open(placement),
        })
    };
    Some(SavedDocks {
        left: dock(DockPlacement::Left)?,
        bottom: dock(DockPlacement::Bottom)?,
    })
}

/// Sizes and opens or closes the docks as saved. A size from a larger window is cut
/// to leave room for the editor area and the handle that resizes the dock.
pub fn apply(saved: SavedDocks, area: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
    let viewport = window.viewport_size();
    let docks = [
        (DockPlacement::Left, saved.left, viewport.width),
        (DockPlacement::Bottom, saved.bottom, viewport.height),
    ];
    area.update(cx, |area, cx| {
        for (placement, dock, room) in docks {
            let size = px(dock.size).min(room - PANEL_MIN_SIZE);
            area.set_dock_size(placement, size, window, cx);
            if area.is_dock_open(placement) != dock.open {
                area.toggle_dock(placement, window, cx);
            }
        }
    });
}

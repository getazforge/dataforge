//! The explorer, output and files docks, between the dock area and their saved form: the
//! project's, and each named layout's.

use df_core::workspace::{SavedDock, SavedLayout};
use gpui_kit::base::PANEL_MIN_SIZE;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::*;

/// How the docks are now, unless the area lacks the explorer's or the output's.
pub fn read(area: &DockArea) -> Option<SavedLayout> {
    let dock = |placement| {
        Some(SavedDock {
            size: f32::from(area.dock_size(placement)?),
            open: area.is_dock_open(placement),
        })
    };
    Some(SavedLayout {
        left: dock(DockPlacement::Left)?,
        bottom: dock(DockPlacement::Bottom)?,
        right: dock(DockPlacement::Right),
    })
}

/// Sizes and opens or closes the docks as saved. A size from a larger window is cut
/// to leave room for the editor area and the handle that resizes the dock. A dock that
/// was not saved stays as it is.
pub fn apply(saved: SavedLayout, area: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
    let viewport = window.viewport_size();
    let beside_left = match saved.left {
        SavedDock { size, open: true } => (viewport.width - px(size)).max(PANEL_MIN_SIZE * 2.),
        _ => viewport.width,
    };
    let docks = [
        (DockPlacement::Left, Some(saved.left), viewport.width),
        (DockPlacement::Bottom, Some(saved.bottom), viewport.height),
        (DockPlacement::Right, saved.right, beside_left),
    ];
    area.update(cx, |area, cx| {
        for (placement, dock, room) in docks {
            let Some(dock) = dock else {
                continue;
            };
            let size = px(dock.size).min(room - PANEL_MIN_SIZE);
            area.set_dock_size(placement, size, window, cx);
            if area.is_dock_open(placement) != dock.open {
                area.toggle_dock(placement, window, cx);
            }
        }
    });
}

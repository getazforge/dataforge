//! The windows docked around the editor area, and how a dock opens and closes.

use df_core::commands::Command;
use df_core::keymap::Action;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::*;

use crate::shortcuts::bind;

actions!(tool_window, [ToggleExplorer, ToggleFiles, ToggleOutput]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWindow {
    Explorer,
    Files,
    Output,
}

impl ToolWindow {
    pub fn of(command: &Command) -> Option<Self> {
        [Self::Explorer, Self::Files, Self::Output]
            .into_iter()
            .find(|window| window.action().id() == command.id())
    }

    pub fn action(self) -> Action {
        match self {
            Self::Explorer => Action::Explorer,
            Self::Files => Action::Files,
            Self::Output => Action::Output,
        }
    }

    pub fn dock(self) -> DockPlacement {
        match self {
            Self::Explorer => DockPlacement::Left,
            Self::Files => DockPlacement::Right,
            Self::Output => DockPlacement::Bottom,
        }
    }
}

pub fn bind_keys(context: &'static str, cx: &mut App) {
    bind(Action::Explorer, ToggleExplorer, context, cx);
    bind(Action::Files, ToggleFiles, context, cx);
    bind(Action::Output, ToggleOutput, context, cx);
}

/// Opens the dock, or closes it when it is open.
pub fn toggle_dock(
    area: &Entity<DockArea>,
    dock: DockPlacement,
    window: &mut Window,
    cx: &mut App,
) {
    area.update(cx, |area, cx| {
        // A zoomed panel covers the docks, so the toggle would show nothing.
        area.set_zoomed_out(window, cx);
        area.toggle_dock(dock, window, cx);
    });
}

/// Opens the dock when it is closed, and has nothing cover it.
pub fn show_dock(area: &Entity<DockArea>, dock: DockPlacement, window: &mut Window, cx: &mut App) {
    if area.read(cx).is_dock_open(dock) {
        area.update(cx, |area, cx| area.set_zoomed_out(window, cx));
    } else {
        toggle_dock(area, dock, window, cx);
    }
}

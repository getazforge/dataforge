//! The commands of the tool windows.

use gpui_kit::*;

use super::Workspace;
use crate::palette::{PaletteHost, ToolWindowRequested};
use crate::tool_window::{
    ToggleExplorer, ToggleFiles, ToggleOutput, ToolWindow, show_dock, toggle_dock,
};

impl Workspace {
    /// Handles the shortcuts of the tool windows on the window's content.
    pub(super) fn on_tool_windows(content: Div, cx: &mut Context<Self>) -> Div {
        content
            .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                this.toggle_tool_window(ToolWindow::Explorer, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| {
                this.toggle_tool_window(ToolWindow::Files, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleOutput, window, cx| {
                this.toggle_tool_window(ToolWindow::Output, window, cx);
            }))
    }

    pub(super) fn tool_window_requested(
        &mut self,
        _: &Entity<PaletteHost>,
        ToolWindowRequested(tool): &ToolWindowRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_tool_window(*tool, window, cx);
    }

    /// Opens the tool window and focuses it, or hides it when it has the focus.
    fn toggle_tool_window(
        &mut self,
        tool: ToolWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = match tool {
            ToolWindow::Explorer => self.explorer.focus_handle(cx),
            ToolWindow::Files => match &self.files {
                Some(files) => files.focus_handle(cx),
                None => return,
            },
            ToolWindow::Output => self.output.focus_handle(cx),
        };
        let dock = tool.dock();
        let open = self.dock_area.read(cx).is_dock_open(dock);
        if open && panel.contains_focused(window, cx) {
            toggle_dock(&self.dock_area, dock, window, cx);
            return;
        }
        show_dock(&self.dock_area, dock, window, cx);
        match tool {
            // The arrows move in its tree, which has a focus of its own.
            ToolWindow::Explorer => self
                .explorer
                .update(cx, |explorer, cx| explorer.take_focus(window, cx)),
            ToolWindow::Files | ToolWindow::Output => panel.focus(window, cx),
        }
    }
}

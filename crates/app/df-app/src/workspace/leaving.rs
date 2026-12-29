//! Leaving the project, for the start window or with the app.

use df_core::workspace::WorkspaceStore;
use gpui_kit::*;

use super::Workspace;
use crate::palette::{CloseProjectRequested, PaletteHost};
use crate::start_window;

impl Workspace {
    /// Leaves the project for the start window, asking first about what would be
    /// lost, as closing the window does.
    pub(super) fn close_project(
        &mut self,
        _: &Entity<PaletteHost>,
        _: &CloseProjectRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            workspace.update(cx, |workspace, cx| workspace.leave(window, cx));
        };
        let may_leave = self.editors.update(cx, |editors, cx| {
            editors.may_close_window(leave, window, cx)
        });
        if may_leave {
            self.leave(window, cx);
        }
    }

    /// Closes the window as its own button does, and the app with it: macOS would keep it
    /// running without one.
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            workspace.update(cx, |workspace, cx| workspace.save_and_quit(window, cx));
        };
        let may_quit = self.editors.update(cx, |editors, cx| {
            editors.may_close_window(leave, window, cx)
        });
        if may_quit {
            self.save_and_quit(window, cx);
        }
    }

    fn save_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        window.remove_window();
        cx.quit();
    }

    /// Saves the project, ends its sessions and replaces the window's content.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config_dir) = &self.setup.config_dir else {
            return;
        };
        let store = WorkspaceStore::new(config_dir);
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        self.setup.sources.read(cx).disconnect_all();
        start_window::follow_close(self.setup.clone(), &store, window, cx);
    }
}

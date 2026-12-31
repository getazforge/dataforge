//! Leaving the project: with the window, for the start window or with the app.

use df_core::workspace::WorkspaceStore;
use gpui_kit::*;

use super::Workspace;
use crate::palette::{CloseProjectRequested, PaletteHost};
use crate::start_window;

/// How the project is left, once nothing would be lost by it.
type Leave = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

impl Workspace {
    /// Leaves the project for the start window.
    pub(super) fn close_project(
        &mut self,
        _: &Entity<PaletteHost>,
        _: &CloseProjectRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_by(Self::leave, window, cx);
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_by(Self::finish_and_close, window, cx);
    }

    /// Closes the window as its own button does, and the app with it: macOS would keep it
    /// running without one.
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_by(Self::finish_and_quit, window, cx);
    }

    /// Whether the system may close the window now. If not, it closes once the user has
    /// answered.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let may_close = self.may_leave(Self::finish_and_close, window, cx);
        if may_close {
            self.finish(cx);
        }
        may_close
    }

    fn leave_by(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(leave, window, cx) {
            leave(self, window, cx);
        }
    }

    /// Whether nothing would be lost. Otherwise it is asked about first, and `leave` runs
    /// when the answers let the project go.
    fn may_leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let workspace = cx.entity();
        let then = move |window: &mut Window, cx: &mut App| {
            workspace.update(cx, |workspace, cx| leave(workspace, window, cx));
        };
        self.editors
            .update(cx, |editors, cx| editors.may_close_window(then, window, cx))
    }

    /// Saves the project and closes the windows beside this one.
    fn finish(&mut self, cx: &mut Context<Self>) {
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        self.windows.update(cx, |windows, cx| windows.close_all(cx));
    }

    fn finish_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(cx);
        window.remove_window();
    }

    fn finish_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_and_close(window, cx);
        cx.quit();
    }

    /// Ends the project's sessions and replaces the window's content.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config_dir) = &self.setup.config_dir else {
            return;
        };
        let store = WorkspaceStore::new(config_dir);
        self.finish(cx);
        self.setup.sources.read(cx).disconnect_all();
        start_window::follow_close(self.setup.clone(), &store, window, cx);
    }
}

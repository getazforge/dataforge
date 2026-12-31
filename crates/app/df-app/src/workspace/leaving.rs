//! Leaving the project: with the window, for the start window or with the app.

use std::rc::Rc;

use df_core::workspace::WorkspaceStore;
use gpui_kit::*;

use super::Workspace;
use crate::data_sources::Then;
use crate::palette::{CloseProjectRequested, PaletteHost, QuitRequested};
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

    pub(super) fn quit_requested<E>(
        &mut self,
        _: &Entity<E>,
        _: &QuitRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quit(window, cx);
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
        let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.leave_by(leave, window, cx);
        };
        if !self.windows_let_leave(again, window, cx) {
            return false;
        }
        let workspace = cx.entity();
        let then: Then = Rc::new(move |window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.leave_unless_changed(leave, window, cx);
            });
        });
        self.editors
            .update(cx, |editors, cx| editors.may_close_window(then, window, cx))
    }

    /// Leaves once the consoles have been asked about, unless something was changed in the
    /// other windows meanwhile.
    fn leave_unless_changed(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.leave_unless_changed(leave, window, cx);
        };
        if self.windows_let_leave(again, window, cx) {
            leave(self, window, cx);
        }
    }

    /// Whether the windows beside this one hold nothing unsaved. Otherwise `again` runs
    /// once one of them does no longer.
    fn windows_let_leave(
        &mut self,
        again: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (main, workspace) = (window.window_handle(), cx.weak_entity());
        let then: Then = Rc::new(move |_, cx| {
            let workspace = workspace.clone();
            cx.defer(move |cx| {
                // Fails only once this window has gone.
                let _ = main.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| again(workspace, window, cx))
                });
            });
        });
        self.windows
            .update(cx, |windows, cx| windows.may_close(&then, cx))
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

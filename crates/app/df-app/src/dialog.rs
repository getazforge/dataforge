//! The modal dialog that does one thing and shows why it failed, shared by the
//! explorer's commands and the named layouts.

use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::InputState;
use gpui_kit::*;

/// The content of a dialog that does something and shows its failure.
pub trait DialogBody: Render + Sized {
    /// What has the focus when the dialog opens.
    fn first_input(&self) -> Option<&Entity<InputState>>;
    fn is_running(&self) -> bool {
        false
    }
    /// A dialog whose answer arrives elsewhere has no failure to show.
    fn failed(&mut self, _error: String, _: &mut Context<Self>) {}
    /// Asked on Escape; a dialog with work to lose says no and asks the user.
    fn allows_close(&mut self, _: &mut Context<Self>) -> bool {
        !self.is_running()
    }
    /// `None` for the dialog's own width.
    fn width() -> Option<Pixels> {
        None
    }
}

/// Why the dialog's action cannot run, or why it failed.
pub fn message(id: impl Into<ElementId>, text: SharedString, color: Hsla) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .text_color(color)
        .child(text)
}

/// A modal that only its Cancel button and Escape close, and neither while its
/// action runs or, for a view that says so, without asking.
pub fn open_dialog<V: DialogBody>(
    title: SharedString,
    view: &Entity<V>,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let view = view.clone();
    let unfocused = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        // The builder runs again on rebuilds, which must not take the focus back.
        if unfocused.replace(false)
            && let Some(input) = view.read(cx).first_input()
        {
            input.focus_handle(cx).focus(window, cx);
        }
        let closing = view.clone();
        let dialog = match V::width() {
            Some(width) => dialog.w(width),
            None => dialog,
        };
        dialog
            .title(title.clone())
            .close_button(false)
            .overlay_closable(false)
            // Enter is left to the content: a statement takes a click.
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| closing.update(cx, |view, cx| view.allows_close(cx)))
            .child(view.clone())
    })
}

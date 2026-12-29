//! The toast of a notice, in the window's corner.

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::*;

use super::{Level, Notice};

/// Tells the toasts of one window apart.
struct Toast;

pub fn show(notice: &Notice, window: &mut Window, cx: &mut App) {
    let kind = match notice.level {
        Level::Success => NotificationType::Success,
        Level::Error => NotificationType::Error,
    };
    // One of the same title replaces the last: the log has both.
    let id = ElementId::from(notice.title.clone());
    let mut toast = Notification::new()
        .id1::<Toast>(id)
        .with_type(kind)
        .title(notice.title.clone());
    if let Some(detail) = &notice.detail {
        toast = toast.message(detail.clone());
    }
    if let Some((label, run)) = notice.action.clone() {
        toast = toast.action(move |_, _, cx| {
            let run = run.clone();
            Button::new("toast-action")
                .label(label)
                .on_click(cx.listener(move |toast, _, window, cx| {
                    toast.dismiss(window, cx);
                    run(window, cx);
                }))
        });
    }
    // After the action, which alone would keep every toast that has one.
    let toast = toast.autohide(notice.level != Level::Error);
    window.push_notification(toast, cx);
}

//! What every window beside the main one has around its content: a title bar, a way to
//! close it with the keyboard, and its share of the app's state.

use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::{CloseRequested, WindowView, Windows};
use crate::palette::{self, Quit, QuitRequested};
use crate::theme;
use crate::title_bar::plain_title_bar;

actions!(windows, [Close]);

const CONTEXT: &str = "ToolWindow";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Close, Some(CONTEXT))]);
}

/// Gives `handle` the focus when the element inside it that had it leaves the window, so
/// that the shortcuts still arrive. A closing dialog is not inside, and gives its focus
/// back by itself.
pub fn keep_focus(handle: &FocusHandle, window: &mut Window, cx: &mut App) {
    let inside = window
        .focus_lost_restore_target(cx)
        .is_some_and(|target| handle.contains(&target, window));
    if inside {
        window.focus(handle, cx);
        // GPUI does not redraw for focus moved by a focus-lost listener.
        window.defer(cx, |window, _| window.refresh());
    }
}

pub(super) struct Frame<V> {
    view: Entity<V>,
    title: SharedString,
    windows: WeakEntity<Windows>,
    _subscriptions: [Subscription; 3],
}

fn ask_to_close<V: WindowView>(view: &Entity<V>, cx: &mut App) {
    view.update(cx, |_, cx| cx.emit(CloseRequested));
}

impl<V: WindowView> Frame<V> {
    pub fn new(
        view: Entity<V>,
        windows: WeakEntity<Windows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = view.read(cx).title();
        window.set_window_title(&title);
        let closing = view.downgrade();
        // Whoever listens to the view closes the window, or asks first.
        window.on_window_should_close(cx, move |_, cx| {
            let closing = closing.upgrade();
            closing.is_none_or(|view| {
                ask_to_close(&view, cx);
                false
            })
        });
        let subscriptions = [
            cx.observe_in(&view, window, |this, view, window, cx| {
                let title = view.read(cx).title();
                if title != this.title {
                    window.set_window_title(&title);
                    this.title = title;
                    cx.notify();
                }
            }),
            cx.observe_window_activation(window, |_, _, cx| theme::blink_caret(cx)),
            cx.on_focus_lost(window, |this, window, cx| {
                keep_focus(&this.view.focus_handle(cx), window, cx);
            }),
        ];
        Self {
            view,
            title,
            windows,
            _subscriptions: subscriptions,
        }
    }
}

impl<V: WindowView> Render for Frame<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let closing = self.view.clone();
        let close = move |_: &mut Window, cx: &mut App| ask_to_close(&closing, cx);
        div()
            .size_full()
            .key_context(palette::CONTEXT)
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                // Fails only while the main window goes.
                let _ = this.windows.update(cx, |_, cx| cx.emit(QuitRequested));
            }))
            .child(
                v_flex()
                    .size_full()
                    .key_context(CONTEXT)
                    .on_action(cx.listener(|this, _: &Close, _, cx| ask_to_close(&this.view, cx)))
                    .children(plain_title_bar(self.title.clone(), close, window, cx))
                    .child(div().flex_1().min_h_0().child(self.view.clone())),
            )
    }
}

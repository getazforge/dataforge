//! One window beside the main one, from when it is asked for until it closes.

use std::path::Path;

use df_core::workspace::WorkspaceStore;
use gpui_kit::*;

use super::Windows;
use super::frame::Frame;
use super::place;
use crate::console::Script;
use crate::notifications::{Level, Notice, notify};
use crate::title_bar::window_options;

/// The window was asked to close: by its button, by Escape or by what it shows.
pub struct CloseRequested;

/// A script of the window is to be opened in a console.
pub struct ScriptRequested(pub Script);

/// What a window of its own shows.
pub trait WindowView: Render + Focusable + EventEmitter<CloseRequested> {
    /// What the place of the window is saved under.
    const NAME: &'static str;
    /// Until the user gives it another.
    const SIZE: Size<Pixels>;

    fn title(&self) -> SharedString;

    /// Takes the keyboard as the window opens.
    fn take_focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle(cx).focus(window, cx);
    }
}

/// Runs `on_event` in `window`. GPUI's own `subscribe_in` would take the one window that it
/// knows an entity by, and `Windows` has several.
pub(super) fn subscribe_in<E: EventEmitter<Event>, Event: 'static>(
    emitter: &Entity<E>,
    window: &Window,
    on_event: impl Fn(&mut Windows, &Entity<E>, &Event, &mut Window, &mut Context<Windows>) + 'static,
    cx: &mut Context<Windows>,
) -> Subscription {
    let (window, windows) = (window.window_handle(), cx.weak_entity());
    App::subscribe(cx, emitter, move |emitter, event, cx| {
        // Fails only while the window or the main one goes.
        let _ = window.update(cx, |_, window, cx| {
            windows.update(cx, |windows, cx| {
                on_event(windows, &emitter, event, window, cx);
            })
        });
    })
}

type Act<V> = Box<dyn FnOnce(&Entity<V>, &mut Window, &mut App)>;

pub(super) struct ToolWindow<V> {
    open: Option<(AnyWindowHandle, Entity<V>)>,
    /// What to do once it is open.
    waiting: Vec<Act<V>>,
    /// The system opened no window: this one shows nothing, ever.
    pub lost: bool,
    /// Dropped before it ends, no window opens.
    _opening: Task<()>,
    _events: Vec<Subscription>,
}

impl<V: WindowView> ToolWindow<V> {
    /// Opens a window on what `build` makes, listened to by `listen`. `kept` finds this
    /// in `Windows`, until it is closed, and `beside` counts the open ones of its kind.
    pub fn open(
        kept: impl Fn(&mut Windows) -> Option<&mut Self> + Copy + 'static,
        beside: usize,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
        listen: impl FnOnce(&Entity<V>, &mut Window, &mut Context<Windows>) -> Vec<Subscription>
        + 'static,
        config_dir: Option<&Path>,
        cx: &mut Context<Windows>,
    ) -> Self {
        let store = config_dir.map(WorkspaceStore::new);
        let saved = cx.background_spawn(async move {
            // One that cannot be read is as good as none.
            store.and_then(|store| store.load_window(V::NAME).ok().flatten())
        });
        let opening = cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let windows = this.clone();
            let opened = this.update(cx, |this, cx| {
                let (bounds, display_id) = place::bounds(saved, V::SIZE, beside, this.main, cx);
                let options = WindowOptions {
                    display_id,
                    window_min_size: Some(place::MIN_SIZE),
                    ..window_options(bounds)
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    let view = build(window, cx);
                    let frame = cx.new(|cx| Frame::new(view.clone(), windows.clone(), window, cx));
                    view.update(cx, |view, cx| view.take_focus(window, cx));
                    let waiting = windows.update(cx, |windows, cx| {
                        let events = listen(&view, window, cx);
                        let Some(kept) = kept(windows) else {
                            return Vec::new();
                        };
                        kept.open = Some((window.window_handle(), view.clone()));
                        kept._events = events;
                        std::mem::take(&mut kept.waiting)
                    });
                    for act in waiting.into_iter().flatten() {
                        act(&view, window, cx);
                    }
                    frame
                })
            });
            let Ok(opened) = opened else {
                return;
            };
            if let Err(error) = opened.await {
                // The main window may be gone too.
                let _ = this.update(cx, |this, cx| {
                    if let Some(kept) = kept(this) {
                        kept.lost = true;
                    }
                    let notice = Notice::new(Level::Error, "Window not opened");
                    notify(notice.detail(error.to_string()), cx);
                });
            }
        });
        Self {
            open: None,
            waiting: Vec::new(),
            lost: false,
            _opening: opening,
            _events: Vec::new(),
        }
    }

    pub fn view(&self) -> Option<&Entity<V>> {
        self.open.as_ref().map(|(_, view)| view)
    }

    /// Does `act` in the window, once it is open and nothing is being updated.
    pub fn when_open(
        &mut self,
        act: impl FnOnce(&Entity<V>, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) {
        match self.open.clone() {
            Some((window, view)) => cx.defer(move |cx| {
                // Fails only once it is closed.
                let _ = window.update(cx, |_, window, cx| act(&view, window, cx));
            }),
            None => self.waiting.push(Box::new(act)),
        }
    }

    /// Brings it to the front.
    pub fn show(&mut self, cx: &mut App) {
        self.when_open(|_, window, _| window.activate_window(), cx);
    }

    /// Closes it and remembers where it was, behind the UI thread.
    pub fn close(self, config_dir: Option<&Path>, cx: &mut App) {
        self.close_then(config_dir, cx, |save, cx| {
            cx.background_spawn(async move { save() }).detach();
        });
    }

    /// [`Self::close`] with the main window, after which nothing may run.
    pub fn close_with_app(self, config_dir: Option<&Path>, cx: &mut App) {
        self.close_then(config_dir, cx, |save, _| save());
    }

    fn close_then(
        mut self,
        config_dir: Option<&Path>,
        cx: &mut App,
        save: impl FnOnce(Box<dyn FnOnce() + Send>, &mut App) + 'static,
    ) {
        let store = config_dir.map(WorkspaceStore::new);
        self.when_open(
            move |_, window, cx| {
                let place = place::of(window);
                window.remove_window();
                let Some(store) = store else {
                    return;
                };
                let write = move || {
                    if let Err(error) = store.save_window(V::NAME, place) {
                        eprintln!("window place not saved: {error}");
                    }
                };
                save(Box::new(write), cx);
            },
            cx,
        );
    }
}

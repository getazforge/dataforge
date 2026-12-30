//! The popup: every place found, to search and go to, over the window.

use df_core::usages::Usages;
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::Escape;
use gpui_kit::component::{ActiveTheme, WindowExt, v_flex};
use gpui_kit::*;

use super::{Found, Place, Text, in_texts};
use crate::backend::Backend;
use crate::explorer::{ExplorerPanel, Node, object_icon};
use crate::palette::{kind_name, restart_highlight};
use crate::popup;

const LIST_HEIGHT: Pixels = px(420.);

enum PopupEvent {
    Chosen(Place),
    Dismiss,
}

struct UsagesPopup {
    title: SharedString,
    state: Entity<CommandState>,
    query: String,
    /// Queries searched so far.
    searches: usize,
    found: Vec<Found>,
    /// Asked for its catalog, which has not answered yet.
    asking: Option<Backend>,
    reading: bool,
    /// Why the catalog, or what of it, could not be read.
    error: Option<SharedString>,
    _closed: Subscription,
}

impl UsagesPopup {
    fn new(node: &Node, asking: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            title: format!("Usages of {}", node.name).into(),
            state: cx.new(|cx| CommandState::new(window, cx)),
            query: String::new(),
            searches: 0,
            found: Vec::new(),
            asking: Some(asking),
            reading: true,
            error: None,
            // Nobody waits for the rest.
            _closed: cx.on_release(|this, _| {
                if let Some(backend) = &this.asking {
                    backend.stop_search();
                }
            }),
        }
    }

    fn take_catalog(&mut self, answer: Result<Usages, String>, cx: &mut Context<Self>) {
        self.asking = None;
        match answer {
            Ok(Usages { found, unread }) => {
                // Above the texts, whichever comes first.
                let objects = found.iter().map(Found::object);
                self.found.splice(0..0, objects);
                let unread: Vec<_> = unread
                    .iter()
                    .map(|kind| format!("{}s", kind_name(kind)))
                    .collect();
                if !unread.is_empty() {
                    self.error = Some(format!("Not read: {}", unread.join(", ")).into());
                }
            }
            Err(error) => self.error = Some(error.into()),
        }
        cx.notify();
    }

    fn take_texts(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        self.reading = false;
        self.found.extend(found);
        cx.notify();
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.trim().to_lowercase();
        self.searches += 1;
        cx.notify();
    }

    fn shown(&self) -> impl Iterator<Item = &Found> {
        self.found.iter().filter(|found| found.has(&self.query))
    }

    fn choose(&mut self, row: usize, cx: &mut Context<Self>) {
        let place = self.shown().nth(row).map(|found| found.place.clone());
        if let Some(place) = place {
            cx.emit(PopupEvent::Chosen(place));
        }
    }

    /// Escape closes at once, where the list alone would first clear the query.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(PopupEvent::Dismiss);
    }
}

impl EventEmitter<PopupEvent> for UsagesPopup {}

impl Focusable for UsagesPopup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for UsagesPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (on_query, on_confirm) = (cx.entity().downgrade(), cx.entity().downgrade());
        let nothing = match self.asking.is_some() || self.reading {
            true => "Searching…",
            false => "No usages",
        };
        let command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .max_h(LIST_HEIGHT)
            .placeholder(self.title.clone())
            .empty(move |_, _, cx| {
                div()
                    .id("usages-empty")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(nothing)
                    .p_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(nothing)
            })
            .on_query(move |query, _, cx| {
                // The popup is gone only once its dialog closed.
                let _ = on_query.update(cx, |this, cx| this.search(query, cx));
            })
            .on_confirm(move |index, _, cx| {
                let _ = on_confirm.update(cx, |this, cx| this.choose(index.row, cx));
            });
        let command = restart_highlight(command, self.searches)
            .group(CommandGroup::new().items(self.shown().map(item)));
        let theme = cx.theme();
        let error = self.error.clone();
        let error = error.map(|error| div().p_2().text_sm().text_color(theme.danger).child(error));
        v_flex()
            .rounded(theme.radius_lg)
            .bg(theme.popover)
            .capture_action(cx.listener(Self::dismiss))
            .child(command)
            .children(error)
    }
}

fn item(found: &Found) -> CommandItem {
    let (label, detail) = (found.label.clone(), found.detail.clone());
    let kind = match &found.place {
        Place::Object(node) => Some(node.kind.clone()),
        Place::Text(..) => None,
    };
    CommandItem::new()
        .label(format!("{label}, {detail}"))
        .child(move |_, cx| {
            let theme = cx.theme();
            let (icon, color) = match &kind {
                Some(kind) => object_icon(kind, cx),
                None => (IconName::SquareTerminal, theme.muted_foreground),
            };
            let name = div().flex_1().min_w_0().truncate().child(label.clone());
            let name = match kind {
                Some(_) => name,
                None => name.font_family(theme.mono_font_family.clone()),
            };
            popup::list_row(Some(popup::list_icon(icon).text_color(color)))
                .child(name)
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail.clone()),
                )
        })
}

/// The popup while its dialog is up.
pub struct UsagesDialog {
    _events: Subscription,
}

/// Opens the popup over the window and looks for the usages of `node`, which is on
/// `backend`. `texts` reads the user's own, off the UI thread, and `chosen` goes to the
/// one picked.
pub fn open<T: 'static>(
    node: &Node,
    backend: &Backend,
    explorer: &Entity<ExplorerPanel>,
    texts: impl FnOnce() -> Vec<Text> + Send + 'static,
    chosen: impl Fn(&mut T, &Place, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) -> UsagesDialog {
    let popup = cx.new(|cx| UsagesPopup::new(node, backend.clone(), window, cx));
    let explorer = explorer.read(cx);
    let (target, index) = (node.path(), explorer.index().clone());
    let listed = explorer.listed_whole(node.source);
    let answer = backend.usages(target.clone(), listed);
    let read = cx.background_spawn(async move { in_texts(texts(), &target, &index) });
    popup.update(cx, |_, cx| {
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| this.take_catalog(answer, cx))
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let found = read.await;
            this.update(cx, |this, cx| this.take_texts(found, cx))
        })
        .detach();
    });
    let dialog = popup::open_search(&popup, window, cx);
    let events = cx.subscribe_in(&popup, window, move |this, _, event, window, cx| {
        // Closing first gives the focus back before the choice moves it elsewhere.
        window.close_dialog_by_id(dialog, cx);
        if let PopupEvent::Chosen(place) = event {
            chosen(this, place, window, cx);
        }
    });
    UsagesDialog { _events: events }
}

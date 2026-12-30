//! A text input that offers what can be typed in it, and takes any other text too. The
//! list opens while typing, or with Down, the arrow or a click; Enter takes the offer
//! highlighted and Escape closes it.

use gpui_kit::assets::IconName;
use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const LIST_HEIGHT: Pixels = px(176.);

pub enum SuggestEvent {
    /// The text is another, typed or picked.
    Changed(SharedString),
    /// Enter, with no offer to take.
    Enter,
}

pub struct SuggestInput {
    pub input: Entity<InputState>,
    /// Names the input and its offers for tests.
    id: SharedString,
    label: &'static str,
    offers: Vec<SharedString>,
    /// The highlighted offer while the list is open, and whether the list has them all
    /// rather than those that match the text.
    open: Option<(usize, bool)>,
    pub disabled: bool,
    scroll: ScrollHandle,
    _events: Subscription,
}

impl EventEmitter<SuggestEvent> for SuggestInput {}

impl SuggestInput {
    pub fn new(
        id: impl Into<SharedString>,
        label: &'static str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let events = cx.subscribe(&input, |this, input, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value();
                this.open = (!this.matches(false, cx).is_empty()).then_some((0, false));
                cx.emit(SuggestEvent::Changed(text));
                cx.notify();
            }
            InputEvent::PressEnter { .. } => cx.emit(SuggestEvent::Enter),
            InputEvent::Blur => this.close(cx),
            InputEvent::Focus => {}
        });
        Self {
            input,
            id: id.into(),
            label,
            offers: Vec::new(),
            open: None,
            disabled: false,
            scroll: ScrollHandle::new(),
            _events: events,
        }
    }

    pub fn set_offers(&mut self, offers: Vec<SharedString>, cx: &mut Context<Self>) {
        self.offers = offers;
        cx.notify();
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    /// Every offer, or those that have the text, the ones that start with it first.
    fn matches(&self, all: bool, cx: &App) -> Vec<SharedString> {
        if all {
            return self.offers.clone();
        }
        let typed = self.input.read(cx).value().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<_> = self
            .offers
            .iter()
            .map(|offer| (offer, offer.to_lowercase()))
            .filter(|(_, lower)| lower.contains(&typed))
            .collect();
        found.sort_by_key(|(_, lower)| (*lower != typed, !lower.starts_with(&typed)));
        found.into_iter().map(|(offer, _)| offer.clone()).collect()
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            cx.notify();
        }
    }

    fn pick(&mut self, offer: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        self.input
            .update(cx, |input, cx| input.set_value(offer.clone(), window, cx));
        cx.emit(SuggestEvent::Changed(offer));
        cx.notify();
    }

    fn accept(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        let Some((highlighted, all)) = self.open else {
            return;
        };
        let offer = self.matches(all, cx).into_iter().nth(highlighted);
        match offer {
            Some(offer) if offer != self.input.read(cx).value() => {
                cx.stop_propagation();
                self.pick(offer, window, cx);
            }
            // The text already is the offer: Enter goes on.
            _ => self.close(cx),
        }
    }

    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() {
            cx.stop_propagation();
            self.close(cx);
        }
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        if self.offers.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.open = Some(match self.open {
            Some((highlighted, all)) => {
                let last = self.matches(all, cx).len().saturating_sub(1);
                let next = if down {
                    (highlighted + 1).min(last)
                } else {
                    highlighted.saturating_sub(1)
                };
                (next, all)
            }
            None => (0, true),
        });
        if let Some((highlighted, _)) = self.open {
            self.scroll.scroll_to_item(highlighted);
        }
        cx.notify();
    }

    fn list(&self, highlighted: usize, all: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (popover, border, chosen) = (theme.popover, theme.border, theme.accent);
        let rows = self.matches(all, cx).into_iter().enumerate();
        v_flex()
            .id((self.id.clone(), 1_usize))
            .occlude()
            .min_w(px(240.))
            .max_h(LIST_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_1()
            .bg(popover)
            .border_1()
            .border_color(border)
            .rounded_md()
            .shadow_md()
            .children(rows.map(|(at, offer)| {
                div()
                    .id((self.id.clone(), at + 2))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(offer.clone())
                    .flex_none()
                    .px_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(at == highlighted, |row| row.bg(chosen))
                    .child(offer.clone())
                    // On the press: the input blurs, which closes the list, before a click.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            this.pick(offer.clone(), window, cx);
                        }),
                    )
            }))
    }
}

impl Render for SuggestInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let arrow = (!self.offers.is_empty()).then(|| {
            Button::new((self.id.clone(), 0_usize))
                .ghost()
                .xsmall()
                .icon(IconName::ChevronDown)
                .accessibility_label("Show options")
                .tab_stop(false)
                .disabled(self.disabled)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle(cx).focus(window, cx);
                    this.open = match this.open {
                        Some(_) => None,
                        None => Some((0, true)),
                    };
                    cx.notify();
                }))
        });
        let input = Input::new(&self.input)
            .small()
            .aria_label(self.label)
            .disabled(self.disabled);
        let input = match arrow {
            Some(arrow) => input.suffix(arrow),
            None => input,
        };
        let list = self.open.map(|(highlighted, all)| {
            let list = self.list(highlighted, all, cx);
            // The list hangs from a line of its own, which is below the input, and is drawn
            // over a dialog that has it.
            div().child(
                deferred(anchored().snap_to_window().child(list)).with_priority(POPUP_PRIORITY),
            )
        });
        v_flex()
            .capture_action(cx.listener(Self::accept))
            .capture_action(cx.listener(Self::dismiss))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(true, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(false, cx)))
            .child(div().id(self.id.clone()).test_support().child(input))
            .children(list)
    }
}

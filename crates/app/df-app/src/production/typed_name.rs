//! The field where a name is typed again before its object is dropped or emptied.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::*;

pub struct TypedName {
    expected: SharedString,
    input: Entity<InputState>,
    _changes: Subscription,
}

impl TypedName {
    /// Draws the view `cx` belongs to again as the name is typed.
    pub fn new<V: 'static>(
        expected: SharedString,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let placeholder = expected.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let changes = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            expected,
            input,
            _changes: changes,
        }
    }

    /// Asks for another name, as when the object to be named changes.
    pub fn expect(&mut self, expected: SharedString, window: &mut Window, cx: &mut App) {
        if self.expected != expected {
            self.input.update(cx, |input, cx| {
                input.set_placeholder(expected.clone(), window, cx);
            });
            self.expected = expected;
        }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn typed(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    pub fn is_typed(&self, cx: &App) -> bool {
        self.typed(cx) == self.expected.trim()
    }

    pub fn render(&self) -> impl IntoElement + use<> {
        v_flex()
            .gap_1()
            .child("Name")
            .child(Input::new(&self.input).aria_label("Name"))
    }
}

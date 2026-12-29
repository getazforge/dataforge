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

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn is_typed(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim() == self.expected.trim()
    }

    pub fn render(&self) -> impl IntoElement + use<> {
        v_flex()
            .gap_1()
            .child("Name")
            .child(Input::new(&self.input).aria_label("Name"))
    }
}

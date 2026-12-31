//! The dialog that asks for the values of a statement's `:name` parameters before a run.

use df_core::ParamValues;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::{DialogBody, open_dialog};

/// The list is scrolled when it is taller.
const LIST_HEIGHT: Pixels = px(320.);
const NAME_WIDTH: Pixels = px(120.);

type Run = Box<dyn FnOnce(ParamValues, &mut Window, &mut App)>;

/// Asks for the value of each of `names`, starting from the one in `known`, then does
/// `run` with them. Cancel and Escape do nothing.
pub(super) fn ask(
    names: Vec<String>,
    known: &ParamValues,
    run: impl FnOnce(ParamValues, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| ParametersView::new(names, known, Box::new(run), window, cx));
    open_dialog("Parameters".into(), &view, window, cx);
}

struct Parameter {
    name: String,
    input: Entity<InputState>,
    null: bool,
}

struct ParametersView {
    parameters: Vec<Parameter>,
    /// Taken by the first submit, so that a second Enter does nothing.
    run: Option<Run>,
    _events: Vec<Subscription>,
}

impl ParametersView {
    fn new(
        names: Vec<String>,
        known: &ParamValues,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let parameters: Vec<_> = names
            .into_iter()
            .map(|name| {
                let value = known.get(&name);
                let text = value.cloned().flatten().unwrap_or_default();
                Parameter {
                    input: cx.new(|cx| InputState::new(window, cx).default_value(text)),
                    null: value == Some(&None),
                    name,
                }
            })
            .collect();
        let events = parameters
            .iter()
            .map(|parameter| {
                cx.subscribe_in(&parameter.input, window, |this, _, event, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit(window, cx);
                    }
                })
            })
            .collect();
        Self {
            parameters,
            run: Some(run),
            _events: events,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.run.take() else {
            return;
        };
        let values = self
            .parameters
            .iter()
            .map(|parameter| {
                let text = || parameter.input.read(cx).value().to_string();
                (parameter.name.clone(), (!parameter.null).then(text))
            })
            .collect();
        window.close_dialog(cx);
        run(values, window, cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let parameter = &self.parameters[index];
        let name = SharedString::from(parameter.name.clone());
        let null = Checkbox::new(("parameter-null", index))
            .label("NULL")
            .checked(parameter.null)
            .on_click(cx.listener(move |this, &checked, _, cx| {
                this.parameters[index].null = checked;
                cx.notify();
            }));
        h_flex()
            .gap_2()
            .child(
                div()
                    .w(NAME_WIDTH)
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_sm()
                    .child(name.clone()),
            )
            .child(
                div().flex_1().child(
                    Input::new(&parameter.input)
                        .aria_label(name)
                        .disabled(parameter.null),
                ),
            )
            .child(null)
    }
}

impl DialogBody for ParametersView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        self.parameters.first().map(|parameter| &parameter.input)
    }
}

impl Render for ParametersView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = (0..self.parameters.len())
            .map(|index| self.row(index, cx))
            .collect();
        v_flex()
            .gap_3()
            // Enter outside the inputs, as on a box just ticked.
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.submit(window, cx)))
            .child(
                v_flex()
                    .id("parameters")
                    .test_support()
                    .gap_2()
                    .max_h(LIST_HEIGHT)
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("parameters-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("parameters-run")
                            .label("Run")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

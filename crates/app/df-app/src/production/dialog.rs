//! The one dialog that asks before a run.

use std::rc::Rc;

use df_core::connection::Environment;
use df_sql::Loss;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::TypedName;
use crate::dialog::{DialogBody, open_dialog};
use crate::source_label;
use crate::visible::visible;

/// The statement is scrolled when it is taller.
const STATEMENT_HEIGHT: Pixels = px(240.);
/// So is the list of what it does.
const EFFECTS_HEIGHT: Pixels = px(120.);

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the dialog shows about a run.
pub struct Question {
    source: String,
    production: bool,
    what: SharedString,
    losses: Vec<Loss>,
}

impl Question {
    /// About running `what` on `source`, which is marked as production.
    pub fn production(source: &str, what: impl Into<SharedString>) -> Self {
        Self {
            production: true,
            ..Self::anywhere(source, what)
        }
    }

    /// About running `what` on a source, whatever it is marked as.
    pub fn anywhere(source: &str, what: impl Into<SharedString>) -> Self {
        Self {
            source: source.to_owned(),
            production: false,
            what: what.into(),
            losses: Vec::new(),
        }
    }

    pub(super) fn about(self, losses: Vec<Loss>) -> Self {
        Self { losses, ..self }
    }

    /// What has to be typed before it runs: the objects production would lose.
    fn names(&self) -> Option<SharedString> {
        let mut names: Vec<_> = self
            .losses
            .iter()
            .filter(|loss| self.production && loss.is_whole())
            .map(Loss::object)
            .collect();
        let mut seen = std::collections::HashSet::new();
        names.retain(|name| seen.insert(*name));
        (!names.is_empty()).then(|| names.join(", ").into())
    }
}

/// Asks `question`, then does `run`; Cancel does nothing.
pub fn ask(
    question: Question,
    run: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = SharedString::from(format!("Run on {}?", question.source));
    let view = cx.new(|cx| QuestionView {
        name: question
            .names()
            .map(|names| TypedName::new(names, window, cx)),
        question,
        run: Rc::new(run),
    });
    open_dialog(title, &view, window, cx);
}

struct QuestionView {
    question: Question,
    name: Option<TypedName>,
    run: Run,
}

impl DialogBody for QuestionView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        self.name.as_ref().map(TypedName::input)
    }
}

impl QuestionView {
    fn effects(&self) -> Option<impl IntoElement + use<>> {
        let losses = &self.question.losses;
        let effects: Vec<_> = losses
            .iter()
            .map(|loss| visible(&loss.to_string()).into_owned())
            .collect();
        (!effects.is_empty()).then(|| {
            v_flex()
                .id("production-effects")
                .test_support()
                .role(Role::Label)
                .aria_label(effects.join("\n"))
                .max_h(EFFECTS_HEIGHT)
                .overflow_y_scroll()
                .children(effects)
        })
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let runnable = self.name.as_ref().is_none_or(|name| name.is_typed(cx));
        let tag = self
            .question
            .production
            .then(|| source_label::environment_tag(Environment::Production));
        h_flex().justify_between().child(div().children(tag)).child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("production-cancel")
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("production-run")
                        .danger()
                        .label("Run")
                        .disabled(!runnable)
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.close_dialog(cx);
                            (this.run)(window, cx);
                        })),
                ),
        )
    }
}

impl Render for QuestionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let what = SharedString::from(visible(&self.question.what).into_owned());
        let statement = div()
            .id("production-statement")
            .test_support()
            .role(Role::Label)
            .aria_label(what.clone())
            .max_h(STATEMENT_HEIGHT)
            .overflow_y_scroll()
            .p_2()
            .rounded_md()
            .bg(cx.theme().muted)
            .font_family(cx.theme().mono_font_family.clone())
            .text_sm()
            .child(what);
        v_flex()
            .gap_3()
            .children(self.effects())
            .child(statement)
            .children(self.name.as_ref().map(TypedName::render))
            .child(self.buttons(cx))
    }
}

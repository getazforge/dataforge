//! How a data source is told apart, and what it is open to: its colour, its environment and
//! whether an AI assistant may use it.

use df_core::connection::{AiAccess, Environment, SourceColor, SourceLabel};
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::DataSourcesPanel;
use crate::form_layout::row;
use crate::source_label::{color_name, dot, environment_name, shade};

const SWATCH: Pixels = px(22.);
const SWATCH_DOT: Pixels = px(12.);

const ENVIRONMENTS: [Option<Environment>; 4] = [
    None,
    Some(Environment::Development),
    Some(Environment::Staging),
    Some(Environment::Production),
];

impl DataSourcesPanel {
    pub(super) fn colors(&self, label: SourceLabel, cx: &mut Context<Self>) -> Div {
        let swatches: Vec<_> = colors()
            .enumerate()
            .map(|(position, color)| {
                swatch(position, color, label.color == color, cx).on_click(cx.listener(
                    move |this, _, _, cx| this.set_label(|label| label.color = color, cx),
                ))
            })
            .collect();
        h_flex().flex_none().gap_0p5().children(swatches)
    }

    pub(super) fn environment_row(&self, label: SourceLabel, cx: &mut Context<Self>) -> Div {
        let group = segmented(
            "source-environment",
            ENVIRONMENTS,
            label.environment,
            |environment| environment.map_or("None", environment_name),
            |this, environment, cx| {
                this.set_label(|label| label.environment = environment, cx);
            },
            cx,
        );
        row("Environment").child(group)
    }

    pub(super) fn ai_access_row(&self, access: AiAccess, cx: &mut Context<Self>) -> Div {
        let group = segmented(
            "source-ai-access",
            [AiAccess::Off, AiAccess::ReadOnly],
            access,
            ai_access_name,
            Self::set_ai_access,
            cx,
        );
        row("AI access").child(group)
    }

    /// No session depends on the label, so how the last test went still holds.
    pub(super) fn set_label(
        &mut self,
        change: impl FnOnce(&mut SourceLabel),
        cx: &mut Context<Self>,
    ) {
        let (Ok(session), Some(id)) = (&mut self.session, self.selected) else {
            return;
        };
        let mut label = session.editor.label(id).unwrap_or_default();
        change(&mut label);
        // The data source is in the list, so it is not refused.
        let _ = session.editor.set_label(id, label);
        self.failure = None;
        cx.notify();
    }
}

/// The colours to choose from, after none.
pub fn colors() -> impl Iterator<Item = Option<SourceColor>> {
    std::iter::once(None).chain(SourceColor::ALL.map(Some))
}

pub fn color_title(color: Option<SourceColor>) -> &'static str {
    color.map_or("None", color_name)
}

/// The dot of the colour, or an empty one for none.
pub fn color_mark(color: Option<SourceColor>, cx: &App) -> Div {
    match color {
        Some(color) => dot(shade(color, cx)),
        None => dot(transparent_black())
            .border_1()
            .border_color(cx.theme().muted_foreground),
    }
}

pub fn ai_access_name(access: AiAccess) -> &'static str {
    match access {
        AiAccess::Off => "Off",
        AiAccess::ReadOnly => "Read only",
    }
}

/// Buttons named `id` and their position, one for each of `values`, of which one is
/// chosen.
fn segmented<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    values: [T; N],
    chosen: T,
    name: fn(T) -> &'static str,
    choose: fn(&mut DataSourcesPanel, T, &mut Context<DataSourcesPanel>),
    cx: &mut Context<DataSourcesPanel>,
) -> impl IntoElement + use<T, N> {
    let buttons = values.into_iter().enumerate().map(|(position, value)| {
        let selected = value == chosen;
        Button::new((id, position))
            .label(name(value))
            .selected(selected)
            // The group's own look of a selected one is hard to see.
            .when(selected, |button| {
                button.bg(cx.theme().primary.opacity(0.3))
            })
    });
    ButtonGroup::new(SharedString::from(format!("{id}s")))
        .outline()
        .small()
        .children(buttons.collect::<Vec<_>>())
        .on_click(cx.listener(move |this, clicked: &Vec<usize>, _, cx| {
            if let Some(value) = clicked.first().and_then(|ix| values.get(*ix)) {
                choose(this, *value, cx);
            }
        }))
}

fn swatch(position: usize, color: Option<SourceColor>, selected: bool, cx: &App) -> Button {
    let name = color_title(color);
    Button::new(("source-color", position))
        .ghost()
        .size(SWATCH)
        .p_0()
        .tooltip(name)
        .accessibility_label(name)
        .toggled(selected)
        .selected(selected)
        .when(selected, |this| {
            this.border_1().border_color(cx.theme().foreground)
        })
        .child(color_mark(color, cx).size(SWATCH_DOT))
}

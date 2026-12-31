//! The colour and environment of each saved data source, wherever the app shows one.

use std::collections::HashMap;

use df_core::connection::{Environment, ProfileStore, SourceColor, SourceLabel};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;

const DOT: Pixels = px(8.);

/// As saved, by the data source's name.
#[derive(Default)]
struct Labels(HashMap<String, SourceLabel>);

impl Global for Labels {}

/// Takes the labels as they are saved now, and draws every window with them. Profiles
/// that cannot be read keep the labels they had: the data sources window says why.
pub fn reload(store: &ProfileStore, cx: &mut App) {
    if let Ok(listed) = store.load_listed() {
        let labels = listed
            .into_iter()
            .map(|(saved, label)| (saved.profile.config.name, label));
        cx.set_global(Labels(labels.collect()));
        cx.refresh_windows();
    }
}

#[cfg(test)]
pub fn set(name: &str, label: SourceLabel, cx: &mut App) {
    cx.set_global(Labels(HashMap::from([(name.to_owned(), label)])));
    cx.refresh_windows();
}

/// The label of the data source `name`; an empty one when it has none or is not saved.
pub fn of(name: &str, cx: &App) -> SourceLabel {
    let label = cx
        .try_global::<Labels>()
        .and_then(|labels| labels.0.get(name));
    label.copied().unwrap_or_default()
}

/// The theme's colour for the data source `name`, when it was given one.
pub fn color_of(name: &str, cx: &App) -> Option<Hsla> {
    of(name, cx).color.map(|color| shade(color, cx))
}

pub fn shade(color: SourceColor, cx: &App) -> Hsla {
    let theme = cx.theme();
    match color {
        SourceColor::Red => theme.red,
        SourceColor::Yellow => theme.yellow,
        SourceColor::Green => theme.green,
        SourceColor::Cyan => theme.cyan,
        SourceColor::Blue => theme.blue,
        SourceColor::Purple => theme.magenta,
        SourceColor::Gray => theme.muted_foreground,
    }
}

pub fn color_name(color: SourceColor) -> &'static str {
    match color {
        SourceColor::Red => "Red",
        SourceColor::Yellow => "Yellow",
        SourceColor::Green => "Green",
        SourceColor::Cyan => "Cyan",
        SourceColor::Blue => "Blue",
        SourceColor::Purple => "Purple",
        SourceColor::Gray => "Gray",
    }
}

pub fn environment_name(environment: Environment) -> &'static str {
    match environment {
        Environment::Development => "Dev",
        Environment::Staging => "Staging",
        Environment::Production => "Prod",
    }
}

/// What the data source is for, in the colour of what a mistake on it costs.
pub fn environment_tag(environment: Environment) -> impl IntoElement {
    let name = environment_name(environment);
    let tag = match environment {
        Environment::Development => Tag::success(),
        Environment::Staging => Tag::warning(),
        Environment::Production => Tag::danger(),
    };
    div()
        .id("environment")
        .test_support()
        .role(Role::Label)
        .aria_label(name)
        .flex_none()
        .child(tag.small().child(name))
}

pub fn dot(color: Hsla) -> Div {
    div().flex_none().size(DOT).rounded_full().bg(color)
}

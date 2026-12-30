//! The page of the shortcuts: the commands that have one, found by name or by key.

use df_core::commands::{Match, search};
use df_core::keymap::{Action, Keymap};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use super::SettingsPanel;
use super::view::search_field;
use crate::form_layout::group;
use crate::theme::row_height;

const ROW: Pixels = px(22.);

pub(super) struct Shortcuts {
    search: Entity<InputState>,
    _searched: Subscription,
}

impl Shortcuts {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPanel>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let searched = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            search,
            _searched: searched,
        }
    }
}

/// A command's name and its keys.
type Shortcut = (&'static str, String);

/// The shortcuts `query` finds: those of the app, then those that only the data grid takes,
/// where they may repeat another's keys.
pub(super) fn shortcuts(query: &str) -> [(&'static str, Vec<Shortcut>); 2] {
    let keymap = Keymap::base();
    let keys = query.trim().to_lowercase();
    let by_name: Vec<_> = search(query, &[], &keymap)
        .iter()
        .map(|found| found.command.id())
        .collect();
    let found: Vec<_> = search("", &[], &keymap)
        .into_iter()
        .filter_map(|Match { command, chord }| {
            let chord = chord?.to_string();
            let found = by_name.contains(&command.id()) || chord.to_lowercase().contains(&keys);
            let in_grid = Action::from_id(command.id()).is_some_and(Action::in_table_grid);
            found.then_some((in_grid, (command.title(), chord)))
        })
        .collect();
    let (grid, general): (Vec<_>, Vec<_>) = found.into_iter().partition(|(in_grid, _)| *in_grid);
    [("General", general), ("Data grid", grid)]
        .map(|(title, found)| (title, found.into_iter().map(|(_, found)| found).collect()))
}

impl SettingsPanel {
    pub(super) fn shortcuts_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.shortcuts.search.read(cx).value();
        let search = search_field("shortcuts-search", &self.shortcuts.search, cx);
        let groups = shortcuts(&query)
            .into_iter()
            .filter(|(_, found)| !found.is_empty())
            .map(|(title, found)| {
                let rows = found.into_iter().map(|shortcut| shortcut_row(shortcut, cx));
                group(title, cx).child(v_flex().children(rows))
            });
        let groups: Vec<_> = groups.collect();
        let none = groups.is_empty().then(|| {
            div()
                .text_color(cx.theme().muted_foreground)
                .child("Nothing found")
        });
        v_flex()
            .p_3()
            .gap_4()
            .child(search)
            .children(groups)
            .children(none)
            .into_any_element()
    }
}

fn shortcut_row((name, keys): Shortcut, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .id(name)
        .test_support()
        .role(Role::ListItem)
        .aria_label(format!("{name}, {keys}"))
        .h(row_height(ROW, cx))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(keys),
        )
}

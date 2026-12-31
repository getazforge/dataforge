//! What the editor area shows with no tab open: what to do next, with its shortcuts.

use df_core::commands::{Command, commands};
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::component::{ActiveTheme, Icon, v_flex};
use gpui_kit::*;

use super::Workspace;
use crate::list_row::list_row;
use crate::popup::command_icon;
use crate::preferences;

const WIDTH: Pixels = px(360.);

/// The commands offered under New console, by id.
const COMMANDS: [&str; 4] = ["find_object", "find_action", "data_sources", "settings"];

impl Workspace {
    /// Covers the dock area's empty centre; `None` while it has a tab.
    pub(super) fn welcome(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        if !self.editors.read(cx).is_empty(cx) {
            return None;
        }
        // The area does not say where its centre is, only what the docks take from it.
        let area = self.dock_area.read(cx);
        let taken = |placement| {
            let size = area
                .is_dock_open(placement)
                .then(|| area.dock_size(placement));
            size.flatten().unwrap_or_default()
        };
        let editors = self.editors.clone();
        let icon = Icon::new(IconName::SquareTerminal);
        let new_console = list_row("welcome-new-console", icon, "New console", None, cx).on_click(
            move |_, window, cx| {
                editors.update(cx, |editors, cx| editors.open_console(window, cx));
            },
        );
        let commands = COMMANDS
            .iter()
            .filter_map(|id| commands().iter().find(|command| command.id() == *id));
        let view = div()
            .id("welcome")
            .test_support()
            .absolute()
            .top_0()
            .right_0()
            .left(taken(DockPlacement::Left))
            .bottom(taken(DockPlacement::Bottom))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(cx.theme().background)
            .child(
                v_flex()
                    .w(WIDTH)
                    .child(new_console)
                    .children(commands.map(|command| self.offer(command, cx))),
            );
        Some(view)
    }

    fn offer(&self, command: &'static Command, cx: &App) -> impl IntoElement + use<> {
        let icon = command_icon(command).map_or_else(Icon::empty, Icon::new);
        let keys = command.shortcut(preferences::keymap(cx));
        let keys = keys.map(|keys| keys.to_string().into());
        let palette = self.palette.clone();
        list_row(
            SharedString::from(format!("welcome-{}", command.id())),
            icon,
            command.title(),
            keys,
            cx,
        )
        .on_click(move |_, window, cx| {
            palette.update(cx, |palette, cx| palette.run(command, window, cx));
        })
    }
}

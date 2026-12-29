//! The bell of the status bar, and the log it opens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{Level, Notice, NoticeLog};
use crate::icons::icon_button;
use crate::output::log::clock;

const WIDTH: Pixels = px(420.);
const HEIGHT: Pixels = px(360.);

pub fn bell(log: &Entity<NoticeLog>, cx: &App) -> impl IntoElement + use<> {
    let unread = log.read(cx).unread();
    let icon = Icon::new(IconName::Bell);
    let icon = if unread > 0 {
        icon.text_color(cx.theme().primary)
    } else {
        icon
    };
    let (opened, shown) = (log.clone(), log.clone());
    Popover::new("notices")
        .anchor(Anchor::BottomRight)
        .p_0()
        .trigger(
            icon_button("open-notices", IconName::Bell, "Notifications")
                .icon(icon)
                .xsmall(),
        )
        .on_open_change(move |_, _, cx| opened.update(cx, |log, cx| log.mark_read(cx)))
        .content(move |_, _, cx| panel(&shown, cx))
}

fn panel(log: &Entity<NoticeLog>, cx: &App) -> impl IntoElement + use<> {
    let notices = log.read(cx).notices();
    let rows: Vec<_> = notices
        .iter()
        .enumerate()
        .rev()
        .map(|(position, notice)| row(position, notice, cx))
        .collect();
    let empty = rows.is_empty();
    let clear = log.clone();
    let border = cx.theme().border;
    v_flex()
        .id("notice-log")
        .test_support()
        .w(WIDTH)
        .text_sm()
        .child(
            h_flex()
                .justify_between()
                .pl_3()
                .pr_1p5()
                .py_1()
                .border_b_1()
                .border_color(border)
                .child("Notifications")
                .child(
                    icon_button("clear-notices", IconName::Trash, "Clear")
                        .xsmall()
                        .disabled(empty)
                        .on_click(move |_, _, cx| clear.update(cx, |log, cx| log.clear(cx))),
                ),
        )
        .child(
            v_flex()
                .id("notice-rows")
                .max_h(HEIGHT)
                .overflow_y_scroll()
                .children(empty.then(|| {
                    div()
                        .p_3()
                        .text_color(cx.theme().muted_foreground)
                        .child("No notifications")
                }))
                .children(rows),
        )
}

fn row(position: usize, notice: &Notice, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (icon, color) = match notice.level {
        Level::Success => (IconName::CircleCheck, theme.success),
        Level::Error => (IconName::CircleX, theme.danger),
    };
    let muted = theme.muted_foreground;
    let action = notice.action.clone().map(|(label, run)| {
        Button::new(("notice-action", position))
            .label(label)
            .xsmall()
            .outline()
            .on_click(move |_, window, cx| run(window, cx))
    });
    h_flex()
        .id(("notice", position))
        .test_support()
        .role(Role::ListItem)
        .aria_label(notice.title.clone())
        .items_start()
        .gap_2()
        .px_3()
        .py_1p5()
        .child(Icon::new(icon).small().text_color(color).mt_0p5())
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(notice.title.clone())
                .children(
                    notice
                        .detail
                        .clone()
                        .map(|detail| div().text_xs().text_color(muted).child(detail)),
                ),
        )
        .children(action)
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(clock(notice.at)),
        )
}

//! What is running now, in the status bar: its name, or how many there are, and a list
//! to stop each.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::icons::icon_button;
use crate::tasks::{RunningTask, Tasks};

const NAME_WIDTH: Pixels = px(220.);
const LIST_WIDTH: Pixels = px(360.);

/// `None` while nothing runs.
pub(super) fn running(tasks: &Entity<Tasks>, cx: &App) -> Option<impl IntoElement + use<>> {
    let titles: Vec<_> = tasks.read(cx).running().map(|task| &task.title).collect();
    let label = match titles.as_slice() {
        [] => return None,
        [title] => (*title).clone(),
        titles => format!("{} running", titles.len()).into(),
    };
    let content = h_flex()
        .gap_1p5()
        .child(Spinner::new().xsmall())
        .child(div().max_w(NAME_WIDTH).truncate().child(label.clone()));
    let shown = tasks.clone();
    let list = Popover::new("tasks")
        .anchor(Anchor::BottomRight)
        .p_1()
        .trigger(
            Button::new("running-tasks")
                .accessibility_label(label)
                .child(content)
                .ghost()
                .xsmall(),
        )
        .content(move |_, _, cx| {
            let tasks: Vec<_> = shown.read(cx).running().cloned().collect();
            let rows = tasks.into_iter().enumerate();
            v_flex()
                .w(LIST_WIDTH)
                .text_sm()
                .children(rows.map(|(position, task)| row(position, task)))
        });
    Some(list)
}

fn row(position: usize, task: RunningTask) -> impl IntoElement {
    h_flex()
        .id(("task", position))
        .test_support()
        .role(Role::ListItem)
        .aria_label(task.title.clone())
        .gap_2()
        .px_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(task.title.clone()),
        )
        .child(
            icon_button(("stop-task", position), IconName::Square, "Stop")
                .xsmall()
                .on_click(move |_, _, cx| task.stop(cx)),
        )
}

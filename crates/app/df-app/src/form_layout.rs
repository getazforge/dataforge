//! The layout the data sources, settings and designer windows share: a list beside a page,
//! pages of labelled rows, and the script a form makes.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use crate::theme::row_height;

const LIST_WIDTH: Pixels = px(240.);
/// As the explorer's rows.
const LIST_ROW: Pixels = px(22.);
/// The strip on top of a list, which holds its tools.
const TOOLS: Pixels = px(32.);
const LABEL_WIDTH: Pixels = px(136.);
/// A form row's least height, so that rows without an input keep the rhythm.
const ROW: Pixels = px(24.);
/// Wider, an input is only harder to read.
pub const PAGE_WIDTH: Pixels = px(620.);

/// `tools` over `rows`, on the left of the window.
pub fn list_pane(
    id: &'static str,
    tools: impl IntoElement,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> Div {
    v_flex()
        .w(LIST_WIDTH)
        .flex_none()
        .h_full()
        .border_r_1()
        .border_color(cx.theme().border)
        .child(h_flex().h(TOOLS).flex_none().px_1().child(tools))
        .child(
            v_flex()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows),
        )
}

/// A row of a [`list_pane`].
pub fn list_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> ListItem {
    ListItem::new(id)
        .selected(selected)
        .h(row_height(LIST_ROW, cx))
        .py_0()
        .px_2()
        .text_sm()
}

/// What follows the pointer while a row called `name` is dragged.
pub fn dragged_label(name: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .px_2()
        .rounded_sm()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .text_sm()
        .child(name)
}

/// `label`, and beside it whatever is added, which starts where it does in every row.
pub fn row(label: impl Into<SharedString>) -> Div {
    h_flex()
        .min_h(ROW)
        .gap_2()
        .child(div().w(LABEL_WIDTH).flex_none().child(label.into()))
}

/// A checkbox, which has its label beside it.
pub fn check_row(checkbox: Checkbox) -> Div {
    h_flex().min_h(ROW).child(checkbox)
}

/// Rows under a heading and its line.
pub fn group(heading: impl Into<SharedString>, cx: &App) -> Div {
    v_flex().gap_2().child(
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading.into()),
            )
            .child(div().flex_1().h(px(1.)).bg(cx.theme().border)),
    )
}

/// A line of text that tests can read.
pub fn line(
    id: &'static str,
    text: SharedString,
) -> impl IntoElement + Styled + StatefulInteractiveElement {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

/// The SQL a form makes, which tests can read.
pub fn script_block(id: &'static str, script: String, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(script.clone())
        .max_h(px(200.))
        .overflow_y_scroll()
        .p_2()
        .rounded_md()
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .child(script)
}

//! Drawing a table, a view or a note.

use df_core::ObjectKind;
use df_core::diagram::{Node, Note};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::camera::Camera;
use super::geometry::{self, COMMENT, HEADER, NOTE_LINE, NOTE_PADDING, ROW, Row, Shown};
use super::view::{READABLE, placed};
use crate::explorer::object_icon;

pub(super) const TITLE_TEXT: Pixels = px(13.);
/// The name of a table whose columns are not drawn, in the pixels of the screen.
const FAR_TITLE_TEXT: Pixels = px(9.);
pub(super) const COMMENT_TEXT: Pixels = px(10.);
pub(super) const TEXT: Pixels = px(12.);
pub(super) const SIDE: Pixels = px(8.);
const KEY_ICON: Pixels = px(11.);

/// A table's card, or a view's: dashed, with a header of another colour.
pub(super) fn card(
    index: usize,
    node: &Node,
    shown: Shown,
    bounds: Bounds<Pixels>,
    camera: Camera,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let zoom = camera.zoom();
    let readable = zoom >= READABLE;
    let (icon, color) = object_icon(&node.kind, cx);
    let is_view = node.kind != ObjectKind::Table;
    let title = h_flex()
        .px(SIDE * zoom)
        .gap(px(6.) * zoom)
        .font_weight(FontWeight::SEMIBOLD)
        .map(|title| {
            if readable {
                title.h(HEADER * zoom).text_size(TITLE_TEXT * zoom)
            } else {
                title.size_full().text_size(FAR_TITLE_TEXT)
            }
        })
        .children(readable.then(|| {
            Icon::new(icon)
                .with_size(TITLE_TEXT * zoom)
                .flex_none()
                .text_color(color)
        }))
        .child(div().min_w_0().truncate().child(node.table.clone()));
    let contents = readable.then(|| geometry::contents(node, shown));
    let header = div().w_full().bg(if is_view {
        color.opacity(0.15)
    } else {
        theme.secondary
    });
    let header = match &contents {
        Some(contents) => header.h(contents.header * zoom).child(title).children(
            contents
                .comment
                .map(|text| comment("diagram-comment", text, zoom, cx).px(SIDE * zoom)),
        ),
        None => header.size_full().child(title),
    };
    let (rows, divider) = contents.map_or_else(Default::default, |it| (it.rows, it.divider));
    placed(bounds)
        .id(("diagram-card", index))
        .role(Role::Group)
        .aria_label(node.table.clone())
        .overflow_hidden()
        .rounded(px(4.) * zoom)
        .border_1()
        .when(is_view, |card| card.border_dashed())
        .border_color(if is_view { color } else { theme.border })
        .bg(theme.popover)
        .cursor_grab()
        .text_size(TEXT * zoom)
        .child(header)
        .children(divider.map(|top| {
            let line = div().absolute().left_0().right_0().top(top * zoom);
            line.border_t_1().border_color(theme.border)
        }))
        // Each at its own height: one after the other, what is rounded off would add up.
        .children(rows.iter().map(|shown| row(shown, zoom, cx)))
}

/// A comment on one line, whole in its tooltip.
fn comment(id: &'static str, text: &str, zoom: f32, cx: &App) -> impl IntoElement + Styled + use<> {
    let text = SharedString::from(text.to_owned());
    let whole = text.clone();
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .h(COMMENT * zoom)
        .line_height(COMMENT * zoom)
        .text_size(COMMENT_TEXT * zoom)
        .text_color(cx.theme().muted_foreground)
        .truncate()
        .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
        .child(text)
}

pub(super) fn note_card(
    index: usize,
    note: &Note,
    bounds: Bounds<Pixels>,
    camera: Camera,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let zoom = camera.zoom();
    let text = (zoom >= READABLE).then(|| note.text.clone());
    placed(bounds)
        .id(("diagram-note", index))
        .role(Role::Note)
        .aria_label(note.text.clone())
        .overflow_hidden()
        .rounded(px(4.) * zoom)
        .border_1()
        .border_color(theme.warning)
        // Nothing under it shows through.
        .bg(theme.popover.blend(theme.warning.opacity(0.15)))
        .cursor_grab()
        .p(NOTE_PADDING * zoom)
        .text_size(TEXT * zoom)
        .line_height(NOTE_LINE * zoom)
        .children(text)
}

fn row(row: &Row<'_>, zoom: f32, cx: &App) -> impl IntoElement + use<> {
    let name = SharedString::from(row.column.name.clone());
    div()
        .id(name.clone())
        .test_support()
        .role(Role::Label)
        .aria_label(name)
        .absolute()
        .left_0()
        .right_0()
        .top(row.top * zoom)
        .px(SIDE * zoom)
        .child(column(row, zoom, cx))
        .children(
            row.comment
                .map(|text| comment("diagram-column-comment", text, zoom, cx)),
        )
}

fn column(row: &Row<'_>, zoom: f32, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .h(ROW * zoom)
        .gap(px(6.) * zoom)
        .line_height(ROW * zoom)
        .children(row.is_key.then(|| {
            Icon::new(IconName::KeyRound)
                .with_size(KEY_ICON * zoom)
                .flex_none()
                .text_color(theme.primary)
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(row.column.name.clone()),
        )
        .child(
            div()
                .max_w(relative(0.6))
                .truncate()
                .text_color(theme.muted_foreground)
                .child(row.column.type_name.clone()),
        )
}

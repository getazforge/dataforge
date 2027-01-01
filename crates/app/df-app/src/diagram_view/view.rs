//! Drawing the diagram: only what is on screen, and the columns only at a size they can be
//! read at.

use df_core::diagram::{Diagram, Edge, Node};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, ElementExt, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::camera::Camera;
use super::geometry::{self, HEADER, Layout, Line, ROW, Row};
use super::mouse::Drag;
use super::{DiagramPanel, Reading, zoom};
use crate::dialog::message;

/// The smallest size the columns and the names of the lines are drawn at.
const READABLE: f32 = 0.35;
const TITLE_TEXT: Pixels = px(13.);
/// The name of a table whose columns are not drawn, in the pixels of the screen.
const FAR_TITLE_TEXT: Pixels = px(9.);
const TEXT: Pixels = px(12.);
const LABEL_TEXT: Pixels = px(10.);
const SIDE: Pixels = px(8.);
const KEY_ICON: Pixels = px(11.);
/// The arrow at the table a line points to.
const ARROW: Size<Pixels> = size(px(8.), px(8.));

impl Render for DiagramPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.weak_entity();
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                // The panel may have been closed.
                let _ = panel.update(cx, |panel, cx| panel.drawn_at(bounds, window, cx));
            })
            .child(match &self.reading {
                Reading::Loading => centred()
                    .child(Spinner::new().small())
                    .child(message(
                        "diagram-loading",
                        "Loading…".into(),
                        cx.theme().muted_foreground,
                    ))
                    .into_any_element(),
                Reading::Failed(error) => centred()
                    .child(message("diagram-error", error.clone(), cx.theme().danger))
                    .child(
                        Button::new("diagram-retry")
                            .label("Retry")
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                    )
                    .into_any_element(),
                Reading::Done(diagram) if diagram.nodes().is_empty() => centred()
                    .child(message(
                        "diagram-empty",
                        "No tables".into(),
                        cx.theme().muted_foreground,
                    ))
                    .into_any_element(),
                Reading::Done(diagram) => self.drawing(diagram, cx).into_any_element(),
            });
        Self::on_zoom_keys(v_flex(), cx)
            .size_full()
            .key_context(zoom::CONTEXT)
            .track_focus(&self.focus_handle)
            .bg(cx.theme().background)
            .child(self.toolbar(cx))
            .child(body)
    }
}

fn centred() -> Div {
    v_flex().size_full().items_center().justify_center().gap_2()
}

impl DiagramPanel {
    /// What is on screen depends on the size of the canvas, known once it has its place.
    fn drawn_at(&mut self, canvas: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas != canvas {
            self.canvas = canvas;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
    }

    fn drawing(&self, diagram: &Diagram, cx: &Context<Self>) -> impl IntoElement + use<> {
        let camera = self.camera;
        let mut layout = Layout::of(diagram);
        let mut target = None;
        let mut dragged = None;
        if let Some(Drag::Card { index, at, .. }) = self.drag {
            let size = layout.cards()[index].size;
            target = Some(Bounds::new(layout.origin_of(layout.cell_at(at)), size));
            layout.place(index, at);
            dragged = Some(index);
        }
        let screen = Bounds::new(Point::default(), self.canvas.size);
        let on_screen = |bounds| camera.bounds_on_canvas(bounds).intersects(&screen);
        let lines: Vec<(usize, &Edge, Line)> = diagram
            .edges()
            .iter()
            .enumerate()
            .filter_map(|(index, edge)| Some((index, edge, layout.line(diagram, edge)?)))
            .filter(|(.., line)| on_screen(line.bounds()) || on_screen(line.label))
            .collect();
        let readable = camera.zoom() >= READABLE;
        let labels = lines
            .iter()
            .filter(|(.., line)| readable && on_screen(line.label));
        let labels: Vec<_> = labels
            .map(|(index, edge, line)| label(*index, edge, line, camera, cx))
            .collect();
        let mut cards: Vec<usize> = (0..diagram.nodes().len())
            .filter(|index| on_screen(layout.cards()[*index]))
            .collect();
        // The one being dragged goes over the others.
        cards.sort_by_key(|index| Some(*index) == dragged);
        let cards = cards.into_iter().map(|index| {
            let bounds = camera.bounds_on_canvas(layout.cards()[index]);
            card(index, &diagram.nodes()[index], bounds, camera, cx).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // The canvas would be dragged too.
                    cx.stop_propagation();
                    this.focus_handle.focus(window, cx);
                    this.grab_card(index, event.position);
                }),
            )
        });
        let cards: Vec<_> = cards.collect();
        let lines = lines.into_iter().map(|(.., line)| line).collect();
        div()
            .id("diagram-canvas")
            .test_support()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| this.grab_canvas(event.position)),
            )
            .on_mouse_move(cx.listener(|this, event, _, cx| this.drag_to(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
            .on_scroll(cx.listener(|this, event, _, cx| this.scroll(event, cx)))
            .children(target.map(|cell| {
                placed(camera.bounds_on_canvas(cell))
                    .rounded(px(4.) * camera.zoom())
                    .bg(cx.theme().drop_target)
            }))
            .child(curves(lines, camera, cx))
            .children(labels)
            .children(cards)
    }
}

fn placed(bounds: Bounds<Pixels>) -> Div {
    div()
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
}

fn card(
    index: usize,
    node: &Node,
    bounds: Bounds<Pixels>,
    camera: Camera,
    cx: &App,
) -> impl InteractiveElement + IntoElement + use<> {
    let theme = cx.theme();
    let zoom = camera.zoom();
    let readable = zoom >= READABLE;
    let title = h_flex()
        .px(SIDE * zoom)
        .bg(theme.secondary)
        .font_weight(FontWeight::SEMIBOLD)
        .map(|title| {
            if readable {
                title.h(HEADER * zoom).text_size(TITLE_TEXT * zoom)
            } else {
                title.size_full().text_size(FAR_TITLE_TEXT)
            }
        })
        .child(div().min_w_0().truncate().child(node.table.clone()));
    let contents = readable.then(|| geometry::contents(node));
    let (rows, divider) = contents.map_or_else(Default::default, |it| (it.rows, it.divider));
    placed(bounds)
        .id(("diagram-card", index))
        .test_support()
        .role(Role::Group)
        .aria_label(node.table.clone())
        .overflow_hidden()
        .rounded(px(4.) * zoom)
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .cursor_grab()
        .text_size(TEXT * zoom)
        .child(title)
        .children(divider.map(|top| {
            let line = div().absolute().left_0().right_0().top(top * zoom);
            line.border_t_1().border_color(theme.border)
        }))
        // Each at its own height: one after the other, what is rounded off would add up.
        .children(rows.iter().map(|shown| row(shown, zoom, cx)))
}

fn row(row: &Row<'_>, zoom: f32, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .absolute()
        .left_0()
        .right_0()
        .top(row.top * zoom)
        .h(ROW * zoom)
        .px(SIDE * zoom)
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

/// The columns of a foreign key and those they point to.
fn label(
    index: usize,
    edge: &Edge,
    line: &Line,
    camera: Camera,
    cx: &App,
) -> impl IntoElement + use<> {
    let text = format!(
        "{} → {}",
        edge.columns.join(", "),
        edge.referenced_columns.join(", ")
    );
    let bounds = camera.bounds_on_canvas(line.label);
    // Beside the card the line leaves.
    let to_the_left = line.label.left() < line.from.x;
    placed(bounds)
        .id(("diagram-line", index))
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .truncate()
        .when(to_the_left, |label| label.text_right())
        .text_size(LABEL_TEXT * camera.zoom())
        .line_height(bounds.size.height)
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// Every line in one path, and every arrow in another.
fn curves(lines: Vec<Line>, camera: Camera, cx: &App) -> impl IntoElement + use<> {
    let color = cx.theme().muted_foreground.opacity(0.7);
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = |place| camera.on_canvas(place) + bounds.origin;
        let mut curves = PathBuilder::stroke(px(1.));
        let mut arrows = PathBuilder::fill();
        for line in &lines {
            let [out, into] = line.controls;
            let tip = line.to;
            let behind = if into.x < tip.x {
                tip.x - ARROW.width
            } else {
                tip.x + ARROW.width
            };
            curves.move_to(at(line.from));
            curves.cubic_bezier_to(at(tip), at(out), at(into));
            arrows.move_to(at(tip));
            arrows.line_to(at(point(behind, tip.y - ARROW.height / 2.)));
            arrows.line_to(at(point(behind, tip.y + ARROW.height / 2.)));
            arrows.close();
        }
        for path in [curves, arrows] {
            // One that cannot be drawn, as an empty one, is left out.
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

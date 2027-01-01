//! Drawing the diagram: only what is on screen, and the columns only at a size they can be
//! read at.

use df_core::diagram::{Diagram, Edge};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, ElementExt, Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::camera::Camera;
use super::cards::{card, note_card};
use super::mouse::Drag;
use super::routes::Line;
use super::{DiagramPanel, Reading, menu, zoom};
use crate::dialog::message;

/// The smallest size the columns and the names of the lines are drawn at.
pub(super) const READABLE: f32 = 0.35;
pub(super) const LABEL_TEXT: Pixels = px(10.);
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
                Reading::Done(diagram) if is_empty(diagram) => centred()
                    .child(message(
                        "diagram-empty",
                        "No tables or views".into(),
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
        let mut drawn = self.drawn(diagram);
        let moved;
        let mut target = None;
        let mut dragged = None;
        if let Some(Drag::Card { index, at, .. }) = self.drag {
            let mut layout = drawn.0.clone();
            let size = layout.cards()[index].size;
            target = Some(Bounds::new(layout.origin_of(layout.cell_at(at)), size));
            layout.place(index, at);
            let lines = layout.lines(diagram);
            moved = (layout, lines);
            drawn = &moved;
            dragged = Some(index);
        }
        let (layout, lines) = drawn;
        let screen = Bounds::new(Point::default(), self.canvas.size);
        let on_screen = |bounds| camera.bounds_on_canvas(bounds).intersects(&screen);
        let lines = lines.iter().copied();
        let lines: Vec<Line> = lines
            .filter(|line| on_screen(line.bounds()) || line.label.is_some_and(on_screen))
            .collect();
        let readable = camera.zoom() >= READABLE;
        let labels = lines.iter().filter_map(|line| {
            let at = line.label.filter(|at| readable && on_screen(*at))?;
            Some(label(&diagram.edges()[line.edge], line, at, camera, cx))
        });
        let labels: Vec<_> = labels.collect();
        let mut cards: Vec<usize> = (0..layout.cards().len())
            .filter(|index| on_screen(layout.cards()[*index]))
            .collect();
        // The one being dragged goes over the others.
        cards.sort_by_key(|index| Some(*index) == dragged);
        let cards = cards.into_iter().map(|index| {
            let bounds = camera.bounds_on_canvas(layout.cards()[index]);
            let note = index.checked_sub(diagram.nodes().len());
            let drawn = match note {
                Some(at) => note_card(at, &diagram.notes()[at], bounds, camera, cx),
                None => card(
                    index,
                    &diagram.nodes()[index],
                    self.parts,
                    bounds,
                    camera,
                    cx,
                ),
            };
            let panel = cx.weak_entity();
            drawn
                .test_support()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        // The canvas would be dragged too.
                        cx.stop_propagation();
                        this.focus_handle.focus(window, cx);
                        match note {
                            Some(at) if event.click_count == 2 => this.edit_note(at, window, cx),
                            _ => this.grab_card(index, event.position),
                        }
                    }),
                )
                .context_menu(move |menu, _, cx| match note {
                    Some(at) => menu::of_note(menu, &panel, at),
                    None => menu::of_card(menu, &panel, index, cx),
                })
        });
        let cards: Vec<_> = cards.collect();
        let panel = cx.weak_entity();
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
            .child(routes(lines, camera, cx))
            .children(labels)
            .children(cards)
            .context_menu(move |menu, window, _| menu::of_canvas(menu, &panel, window))
    }
}

fn is_empty(diagram: &Diagram) -> bool {
    diagram.nodes().is_empty() && diagram.notes().is_empty()
}

pub(super) fn placed(bounds: Bounds<Pixels>) -> Div {
    div()
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
}

/// The columns of a foreign key and those they point to.
pub(super) fn line_name(edge: &Edge) -> String {
    format!(
        "{} → {}",
        edge.columns.join(", "),
        edge.referenced_columns.join(", ")
    )
}

fn label(
    edge: &Edge,
    line: &Line,
    at: Bounds<Pixels>,
    camera: Camera,
    cx: &App,
) -> impl IntoElement + use<> {
    let text = line_name(edge);
    let bounds = camera.bounds_on_canvas(at);
    // Beside the card the line leaves.
    let to_the_left = at.left() < line.from().x;
    placed(bounds)
        .id(("diagram-line", line.edge))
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
fn routes(lines: Vec<Line>, camera: Camera, cx: &App) -> impl IntoElement + use<> {
    let color = cx.theme().muted_foreground.opacity(0.7);
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = |place| camera.on_canvas(place) + bounds.origin;
        let mut routes = PathBuilder::stroke(px(1.));
        // Those at the same place are one: the default rule leaves out what two of them cover.
        let mut arrows = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        for line in &lines {
            let tip = line.to();
            let behind = if line.points[4].x < tip.x {
                tip.x - ARROW.width
            } else {
                tip.x + ARROW.width
            };
            routes.move_to(at(line.from()));
            for turn in &line.points[1..] {
                routes.line_to(at(*turn));
            }
            arrows.move_to(at(tip));
            arrows.line_to(at(point(behind, tip.y - ARROW.height / 2.)));
            arrows.line_to(at(point(behind, tip.y + ARROW.height / 2.)));
            arrows.close();
        }
        for path in [routes, arrows] {
            // One that cannot be drawn, as an empty one, is left out.
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

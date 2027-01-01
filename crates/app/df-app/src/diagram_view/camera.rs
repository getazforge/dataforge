//! Which part of the diagram is on screen, and how large.

use gpui_kit::*;

const LEAST: f32 = 0.05;
const MOST: f32 = 2.;
/// Around the diagram, in the pixels of the screen.
const MARGIN: Pixels = px(24.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    zoom: f32,
    /// The corner of the diagram, from the one of the canvas.
    offset: Point<Pixels>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.,
            offset: point(MARGIN, MARGIN),
        }
    }
}

impl Camera {
    pub fn zoom(self) -> f32 {
        self.zoom
    }

    /// Moves `content` over a canvas of this size, but not out of it.
    pub fn pan(&mut self, by: Point<Pixels>, content: Bounds<Pixels>, canvas: Size<Pixels>) {
        let shown = self.bounds_on_canvas(content);
        let within = |by: Pixels, start: Pixels, end: Pixels, side: Pixels| {
            by.max((MARGIN - end).min(Pixels::ZERO))
                .min((side - MARGIN - start).max(Pixels::ZERO))
        };
        self.offset += point(
            within(by.x, shown.left(), shown.right(), canvas.width),
            within(by.y, shown.top(), shown.bottom(), canvas.height),
        );
    }

    /// Changes the size and leaves what is at `around`, a point of the canvas, in place.
    pub fn zoom_to(&mut self, zoom: f32, around: Point<Pixels>) {
        let fixed = self.in_diagram(around);
        self.zoom = zoom.clamp(LEAST, MOST);
        self.offset = around - fixed * self.zoom;
    }

    /// Centres `content` in a canvas of this size, smaller if it does not fit.
    pub fn fit(&mut self, content: Bounds<Pixels>, canvas: Size<Pixels>) {
        let room = |side: Pixels| (side - MARGIN * 2.).max(px(1.));
        let across = room(canvas.width) / content.size.width;
        let down = room(canvas.height) / content.size.height;
        self.zoom = across.min(down).clamp(LEAST, 1.);
        let middle = point(canvas.width / 2., canvas.height / 2.);
        self.offset = middle - content.center() * self.zoom;
    }

    /// The point of the diagram shown at a point of the canvas.
    pub fn in_diagram(self, at: Point<Pixels>) -> Point<Pixels> {
        (at - self.offset) / self.zoom
    }

    pub fn on_canvas(self, at: Point<Pixels>) -> Point<Pixels> {
        at * self.zoom + self.offset
    }

    pub fn bounds_on_canvas(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let size = bounds.size;
        Bounds::new(
            self.on_canvas(bounds.origin),
            gpui_kit::size(size.width * self.zoom, size.height * self.zoom),
        )
    }
}

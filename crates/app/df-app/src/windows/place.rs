//! Where a window opens, and where it was left.

use df_core::workspace::WindowPlace;
use gpui_kit::*;

pub(super) const MIN_SIZE: Size<Pixels> = size(px(520.), px(360.));
/// So that a window does not hide the last one under it.
const STEP: Pixels = px(24.);

pub(super) fn of(window: &Window) -> WindowPlace {
    // With the shadow it may draw around itself, as it is opened: without, it would open
    // smaller each time.
    let bounds = window.window_bounds().get_bounds();
    WindowPlace {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
    }
}

/// Where the window goes and on which screen: where it was left, or over the main window,
/// but always inside a screen. Each of its kind that is open moves it a step aside.
pub(super) fn bounds(
    saved: Option<WindowPlace>,
    first: Size<Pixels>,
    beside: usize,
    main: AnyWindowHandle,
    cx: &mut App,
) -> (Bounds<Pixels>, Option<DisplayId>) {
    let main = main.update(cx, |_, window, cx| {
        let display = window.display(cx).map(|display| display.id());
        (window.bounds(), display)
    });
    let (main, main_display) = main.unwrap_or_default();
    let mut wanted = match saved {
        Some(place) => Bounds::new(
            point(px(place.x), px(place.y)),
            size(px(place.width), px(place.height)),
        ),
        None => Bounds::centered_at(main.center(), first),
    };
    let step = STEP * beside as f32;
    wanted.origin += point(step, step);
    let mut screens: Vec<_> = cx
        .displays()
        .iter()
        .map(|display| (display.visible_bounds(), display.id()))
        .collect();
    // On macOS a place is relative to its screen, so that every one may have it.
    screens.sort_by_key(|(_, id)| Some(*id) != main_display);
    let holds = |(screen, _): &&(Bounds<Pixels>, DisplayId)| screen.contains(&wanted.center());
    match screens.iter().find(holds).or(screens.first()) {
        Some((screen, id)) => (fit(wanted, *screen), Some(*id)),
        None => (wanted, None),
    }
}

/// The nearest place inside the screen, no larger than it.
fn fit(wanted: Bounds<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = wanted.size.max(&MIN_SIZE).min(&screen.size);
    let last = screen.bottom_right() - point(size.width, size.height);
    Bounds::new(wanted.origin.min(&last).max(&screen.origin), size)
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Pixels, fit, point, px, size};

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_window_stays_inside_the_screen_and_no_larger() {
        let screen = at(0., 30., 1280., 690.);
        for (wanted, placed) in [
            (at(100., 100., 900., 600.), at(100., 100., 900., 600.)),
            (at(-50., 0., 900., 600.), at(0., 30., 900., 600.)),
            (at(3000., 500., 900., 600.), at(380., 120., 900., 600.)),
            (at(10., 40., 4000., 2000.), at(0., 30., 1280., 690.)),
            (at(100., 100., 1., 1.), at(100., 100., 520., 360.)),
        ] {
            assert_eq!(fit(wanted, screen), placed, "{wanted:?}");
        }
    }
}

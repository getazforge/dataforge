//! GPUI spike for decision O-02.
//!
//! A dock with an explorer tree (100 000 nodes), a SQL console with
//! completion, and a grid over 10 000 000 synthetic rows. With
//! `--bench <scenario>` it drives one of them for a fixed number of steps,
//! prints GPUI's own frame costs and the process memory, and quits.

mod bench;
mod console;
mod explorer;
mod grid;
mod workspace;

use gpui_kit::*;

fn main() {
    let scenario = bench::Scenario::from_args();
    profiler::set_trace_enabled(true);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| workspace::Workspace::new(scenario, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

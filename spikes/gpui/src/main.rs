//! GPUI spike for decisions O-02 and M0.
//!
//! A dock with an explorer tree, a SQL console and a grid. By default the window
//! drives the headless core against the `dfaudit-pg-a` container, with the core on a
//! Tokio thread of its own (see `backend`). `--synthetic` shows synthetic data instead:
//! 100 010 tree nodes and 10 000 000 computed rows. With `--bench <scenario>` it runs
//! one scripted scenario, prints GPUI's own frame costs and the process memory, and
//! quits; every scenario but `live` uses the synthetic data.

mod backend;
mod bench;
mod console;
mod explorer;
mod grid;
mod workspace;

use gpui_kit::*;

fn main() -> anyhow::Result<()> {
    let scenario = bench::Scenario::from_args();
    let synthetic = std::env::args().any(|arg| arg == "--synthetic")
        || scenario.is_some_and(bench::Scenario::is_synthetic);
    let backend = if synthetic {
        None
    } else {
        Some(backend::Backend::start()?)
    };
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
                cx.new(|cx| workspace::Workspace::new(scenario, backend, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

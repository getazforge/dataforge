//! The DataForge desktop app: an explorer dock, SQL consoles and an output dock,
//! driving the headless core on a Tokio thread of its own (see `backend`).

mod backend;
mod config_dir;
mod console;
mod data_sources;
mod dialog;
mod editor_area;
mod explorer;
mod grid;
mod layouts;
mod output;
mod palette;
mod query_history;
mod saved_tabs;
mod shortcuts;
mod status_bar;
mod toolbar;
mod workspace;

use std::sync::Arc;

use forge_secrets::{KeychainStore, SecretStore};
use gpui_kit::*;

fn main() -> anyhow::Result<()> {
    let secrets: Arc<dyn SecretStore> = Arc::new(KeychainStore::new("DataForge"));
    let config_dir = config_dir::from_env()
        .map_err(|why| {
            eprintln!("open tabs, dock sizes, layouts and data sources will not be saved: {why}")
        })
        .ok();
    let source = backend::ActiveSource::first_saved(config_dir.as_deref(), secrets.clone());
    let backend = backend::Backend::start(source)?;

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
                cx.new(|cx| workspace::Workspace::new(backend, config_dir, secrets, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

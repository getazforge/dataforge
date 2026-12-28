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
mod icons;
mod layouts;
mod main_menu;
mod output;
mod palette;
mod query_history;
mod saved_tabs;
mod settings_page;
mod shortcuts;
mod start_window;
mod status_bar;
mod theme;
mod toolbar;
mod workspace;

use std::path::Path;
use std::sync::Arc;

use df_core::{Settings, SettingsStore};
use forge_secrets::{KeychainStore, SecretStore};
use gpui_kit::*;

fn main() -> anyhow::Result<()> {
    let secrets: Arc<dyn SecretStore> = Arc::new(KeychainStore::new("DataForge"));
    let config_dir = config_dir::from_env()
        .map_err(|why| {
            eprintln!(
                "settings keep their defaults, and open tabs, dock sizes, layouts and data sources will not be saved: {why}"
            )
        })
        .ok();
    let settings = load_settings(config_dir.as_deref());
    let source = backend::ActiveSource::first_saved(config_dir.as_deref(), secrets.clone());
    let backend = backend::Backend::start(source)?;

    gpui_kit::application()
        .with_assets(icons::IconAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(config_dir.as_deref(), cx);
            let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
            let setup = workspace::Setup {
                backend,
                config_dir,
                settings,
                secrets,
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let project = saved_tabs::DEFAULT_PROJECT.to_owned();
                cx.new(|cx| workspace::Workspace::new(setup, project, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

/// The saved settings, or the defaults when they cannot be read. A damaged file stays
/// as it is.
fn load_settings(config_dir: Option<&Path>) -> Settings {
    let Some(config_dir) = config_dir else {
        return Settings::default();
    };
    SettingsStore::new(config_dir)
        .load()
        .unwrap_or_else(|error| {
            eprintln!("settings keep their defaults: {error}");
            Settings::default()
        })
}

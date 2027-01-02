//! The DataForge desktop app: an explorer dock, SQL consoles and an output dock,
//! driving the headless core on a Tokio thread of its own (see `backend`).

// Without this, Windows opens a console beside the window. Debug builds keep it for messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod appimage;
mod backend;
mod certificate_prompt;
mod check_list;
mod console;
mod data_sources;
mod data_transfer;
mod diagram_view;
mod dialog;
mod dump;
mod editor_area;
mod engine_icon;
mod explorer;
mod exposure_mark;
mod files;
mod focus;
mod form_layout;
mod grid;
mod highlighter;
mod icons;
mod key_viewer;
mod layouts;
mod list_row;
mod main_menu;
mod notifications;
mod output;
mod palette;
mod password_prompt;
mod popup;
mod preferences;
mod production;
mod project_store;
mod query_history;
mod saved_tabs;
mod sessions;
mod settings_page;
mod shortcuts;
mod source_label;
mod start_window;
mod status_bar;
mod stripe;
mod structure_compare;
mod suggest;
mod table_designer;
mod tasks;
mod theme;
mod title_bar;
mod tool_window;
mod toolbar;
mod transfer;
mod usages;
mod visible;
mod windows;
mod workspace;

use std::sync::Arc;

use df_core::config_dir;
use forge_secrets::{KeychainStore, SecretStore};
use gpui_kit::*;

fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    if let Some((program, arguments)) = appimage::handover(std::env::args_os().skip(1)) {
        return Err(appimage::become_sibling(program, arguments).into());
    }
    let secrets: Arc<dyn SecretStore> =
        Arc::new(KeychainStore::new(df_core::connection::KEYCHAIN_SERVICE));
    let config_dir = config_dir::from_env()
        .map_err(|why| {
            eprintln!(
                "settings keep their defaults, and open tabs, dock sizes, layouts and data sources will not be saved: {why}"
            )
        })
        .ok();
    if let Some(directory) = &config_dir
        && let Err(error) = forge_files::make_private_dir(directory)
    {
        eprintln!("the settings folder may be readable by others: {error}");
    }
    let store = config_dir
        .as_deref()
        .map(|directory| backend::profile_store(directory, secrets));
    let sources = backend::Sources::open(store)?;

    gpui_kit::application()
        .with_assets(icons::IconAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(config_dir.as_deref(), cx);
            let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
            let setup = workspace::Setup {
                sources: cx.new(|_| sources),
                config_dir,
            };
            gpui_kit::open_window(title_bar::window_options(bounds), cx, move |window, cx| {
                theme::follow_system(window, cx);
                let project = saved_tabs::DEFAULT_PROJECT.to_owned();
                cx.new(|cx| workspace::Workspace::new(setup, project, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

//! The windows beside the main one, one of each kind. They are the main window's: it asks
//! about what is unsaved in them before it goes, and takes them with it.

mod frame;
mod place;
mod settings;
#[cfg(test)]
pub(crate) mod tests;
mod tool_window;

use std::path::PathBuf;

use gpui_kit::*;

use crate::backend::Sources;
use crate::editor_area::EditorArea;
use crate::palette::QuitRequested;
use crate::settings_page::SettingsPanel;
pub use frame::{bind_keys, keep_focus};
use tool_window::ToolWindow;
pub use tool_window::{CloseRequested, WindowView};

/// Opens the windows of a project and knows which are open.
pub struct Windows {
    main: AnyWindowHandle,
    editors: Entity<EditorArea>,
    sources: Entity<Sources>,
    /// Without it no place is remembered.
    config_dir: Option<PathBuf>,
    settings: Option<ToolWindow<SettingsPanel>>,
}

impl EventEmitter<QuitRequested> for Windows {}

impl Windows {
    pub fn new(
        main: AnyWindowHandle,
        editors: Entity<EditorArea>,
        sources: Entity<Sources>,
        config_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            main,
            editors,
            sources,
            config_dir,
            settings: None,
        }
    }

    /// Closes every window, with whatever is unsaved in it.
    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        let directory = self.config_dir.as_deref();
        if let Some(window) = self.settings.take() {
            window.close_with_app(directory, cx);
        }
    }
}

//! The windows beside the main one: one of each kind, a designer for each table and a
//! compare for each pair of schemas. The main window asks about what is unsaved in them
//! before it goes, and takes them with it.

mod data_sources;
mod designer;
mod frame;
mod place;
mod settings;
mod source_change;
mod structure;
#[cfg(test)]
pub(crate) mod tests;
mod tool_window;

use std::path::PathBuf;

use gpui_kit::*;

use crate::backend::{Backend, Sources};
use crate::console::Script;
use crate::data_sources::Then;
use crate::editor_area::EditorArea;
use crate::explorer::ExplorerPanel;
use crate::palette::QuitRequested;
use crate::settings_page::SettingsPanel;
pub use frame::{bind_keys, keep_focus};
use tool_window::ToolWindow;
pub use tool_window::{CloseRequested, ScriptRequested, WindowView};

/// Opens the windows of a project and knows which are open.
pub struct Windows {
    main: AnyWindowHandle,
    editors: Entity<EditorArea>,
    sources: Entity<Sources>,
    explorer: Entity<ExplorerPanel>,
    /// Without it no place is remembered.
    config_dir: Option<PathBuf>,
    settings: Option<ToolWindow<SettingsPanel>>,
    data_sources: Option<data_sources::DataSources>,
    /// While a data source is changed without its window: what waits for that.
    changing: Option<Vec<source_change::Act>>,
    designers: Vec<designer::Designer>,
    structures: Vec<structure::Structure>,
    /// Of the next designer or structure compare.
    next_number: usize,
}

impl EventEmitter<QuitRequested> for Windows {}

impl Windows {
    pub fn new(
        main: AnyWindowHandle,
        editors: Entity<EditorArea>,
        sources: Entity<Sources>,
        explorer: Entity<ExplorerPanel>,
        config_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            main,
            editors,
            sources,
            explorer,
            config_dir,
            settings: None,
            data_sources: None,
            changing: None,
            designers: Vec::new(),
            structures: Vec::new(),
            next_number: 0,
        }
    }

    /// Whether every window may close without losing anything. Otherwise the first that may
    /// not asks, and `then` runs in it once it may: another may still have to ask.
    pub fn may_close(&mut self, then: &Then, cx: &mut Context<Self>) -> bool {
        self.change_lets_close(then, cx)
            && self.sources_let_close(then, cx)
            && self.designs_let_close(then, cx)
    }

    /// Opens `script` in a new console of `source`, in the main window.
    fn open_script(&self, script: Script, source: Backend, cx: &mut Context<Self>) {
        let editors = self.editors.clone();
        // Fails only while the main window goes.
        let _ = self.main.update(cx, |_, window, cx| {
            window.activate_window();
            editors.update(cx, |editors, cx| {
                editors.open_script(script, source, window, cx);
            });
        });
    }

    /// Closes every window, with whatever is unsaved in it.
    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        let directory = self.config_dir.as_deref();
        if let Some(window) = self.settings.take() {
            window.close_with_app(directory, cx);
        }
        if let Some(kept) = self.data_sources.take() {
            kept.window.close_with_app(directory, cx);
        }
        for designer in self.designers.drain(..) {
            designer.window.close_with_app(directory, cx);
        }
        for structure in self.structures.drain(..) {
            structure.window.close_with_app(directory, cx);
        }
    }
}

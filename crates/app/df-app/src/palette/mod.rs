//! The command palette: commands by name, and database objects after `@`, in a
//! dialog over the window.

mod keys;
mod results;
#[cfg(test)]
pub(crate) mod tests;
mod view;

use df_core::commands::Command;
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::*;

use crate::about;
use crate::editor_area::EditorArea;
use crate::explorer::{ExplorerPanel, runs_on_database};
use crate::focus::{Focus, Takes};
use crate::layouts::Layouts;
use crate::popup;
use crate::tool_window::ToolWindow;
use crate::windows::Windows;
pub use keys::{CONTEXT, OpenCommands, OpenObjects, OpenSettings, Quit, bind_keys};
pub use results::kind_name;
use results::{AppCommand, Available, Targets};
pub(crate) use view::restart_highlight;
use view::{Palette, PaletteEvent};

/// Close project was chosen; the window does it.
pub struct CloseProjectRequested;

/// Quit was chosen; the window does it.
pub struct QuitRequested;

/// A tool window was chosen; the window opens or hides it.
pub struct ToolWindowRequested(pub ToolWindow);

/// Opens the palette and does what is chosen in it.
pub struct PaletteHost {
    explorer: Entity<ExplorerPanel>,
    editors: Entity<EditorArea>,
    windows: Entity<Windows>,
    layouts: Entity<Layouts>,
    /// False without a configuration folder, which query files need.
    has_files: bool,
    can_close_project: bool,
    /// Command ids, the latest used first. Kept only while the window lives: where
    /// the app's local store is, is undecided.
    recent: Vec<&'static str>,
    open: Option<(DialogId, Subscription)>,
}

impl PaletteHost {
    pub fn new(
        explorer: Entity<ExplorerPanel>,
        editors: Entity<EditorArea>,
        windows: Entity<Windows>,
        layouts: Entity<Layouts>,
        has_files: bool,
        can_close_project: bool,
    ) -> Self {
        Self {
            explorer,
            editors,
            windows,
            layouts,
            has_files,
            can_close_project,
            recent: Vec::new(),
            open: None,
        }
    }

    /// Opens the palette with `query` already typed.
    pub fn open(&mut self, query: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        // Another dialog, such as a confirmation, is answered first.
        if window.has_active_dialog(cx) {
            return;
        }
        let explorer = self.explorer.clone();
        let recent = self.recent.clone();
        let focus = Focus::now(window, cx).takes(window, cx);
        let available = self.available(focus, cx);
        let palette = cx.new(|cx| Palette::new(query, explorer, recent, available, window, cx));
        let events = cx.subscribe_in(&palette, window, Self::chosen);
        let dialog = popup::open_search(&palette, window, cx);
        self.open = Some((dialog, events));
    }

    fn available(&self, focus: Takes, cx: &App) -> Available {
        let console = self.editors.read(cx).active_console();
        Available {
            focus,
            console: console
                .map_or_else(Default::default, |console| console.read(cx).available(cx)),
            new: self.explorer.read(cx).offers_new(cx),
            layouts: self.layouts.read(cx).available(),
            panes: self.editors.read(cx).panes(cx),
            project: self.can_close_project,
            files: self.has_files,
            movable: self.explorer.read(cx).moves_selected(cx),
            database: self.explorer.read(cx).selected_database(cx).is_some(),
        }
    }

    /// Whether the palette would offer `command` as enabled now, with the focus
    /// in what takes `focus`.
    pub fn can_run(&self, command: &Command, focus: Takes, cx: &App) -> bool {
        self.targets(focus, cx).accept(command)
    }

    fn targets<'a>(&self, focus: Takes, cx: &'a App) -> Targets<'a> {
        let explorer = self.explorer.read(cx);
        Targets {
            node: explorer.selected_node(cx),
            explorer,
            available: self.available(focus, cx),
        }
    }

    /// Whether `command`, which the console has too, is meant for the explorer's object:
    /// the explorer has the focus, or the caret is on nothing it can run on.
    fn is_for_node(&self, command: &Command, window: &Window, cx: &App) -> bool {
        let targets = self.targets(Takes::default(), cx);
        let focused = self.explorer.focus_handle(cx).contains_focused(window, cx);
        targets.on_node(command) && (focused || !targets.on_name(command))
    }

    fn chosen(
        &mut self,
        _: &Entity<Palette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Closing first gives the focus back before the choice moves it elsewhere.
        if let Some((dialog, _)) = &self.open {
            window.close_dialog_by_id(*dialog, cx);
        }
        match event {
            PaletteEvent::Run(command) => self.run(command, window, cx),
            PaletteEvent::Reveal(node) => self
                .editors
                .update(cx, |editors, cx| editors.reveal_object(node, window, cx)),
            PaletteEvent::OpenData(node) => {
                self.explorer
                    .update(cx, |explorer, cx| explorer.open_data(node, cx));
            }
            PaletteEvent::Dismiss => {}
        }
    }

    /// Does what choosing `command` does, here and in the main menu.
    pub fn run(&mut self, command: &'static Command, window: &mut Window, cx: &mut Context<Self>) {
        self.recent.retain(|id| *id != command.id());
        self.recent.insert(0, command.id());
        let app = AppCommand::of(command);
        match app.filter(|_| !self.is_for_node(command, window, cx)) {
            Some(AppCommand::Console(command)) => {
                if let Some(console) = self.editors.read(cx).active_console().cloned() {
                    console.update(cx, |console, cx| console.run_command(command, window, cx));
                }
            }
            Some(AppCommand::New) => {
                self.editors
                    .update(cx, |editors, cx| editors.show_explorer(window, cx));
                self.explorer
                    .update(cx, |explorer, cx| explorer.open_new(window, cx));
            }
            Some(AppCommand::Settings) => self
                .windows
                .update(cx, |windows, cx| windows.open_settings(None, cx)),
            Some(AppCommand::DataSources) => self
                .windows
                .update(cx, |windows, cx| windows.open_data_sources(cx)),
            Some(AppCommand::NewQueryFile) => self
                .editors
                .update(cx, |editors, cx| editors.new_query_file(window, cx)),
            Some(AppCommand::ToolWindow(tool)) => cx.emit(ToolWindowRequested(tool)),
            Some(AppCommand::Sessions) => self
                .editors
                .update(cx, |editors, cx| editors.show_sessions(window, cx)),
            Some(AppCommand::MoveToFolder) => self
                .explorer
                .update(cx, |explorer, cx| explorer.move_selected(window, cx)),
            Some(AppCommand::CloseProject) => cx.emit(CloseProjectRequested),
            Some(AppCommand::Quit) => cx.emit(QuitRequested),
            Some(AppCommand::About) => about::open(window, cx),
            Some(AppCommand::FindObject) => self.open("@", window, cx),
            Some(AppCommand::FindAction) => self.open("", window, cx),
            Some(AppCommand::Layout(command)) => self
                .layouts
                .update(cx, |layouts, cx| layouts.run(command, window, cx)),
            Some(AppCommand::Pane(command)) => self
                .editors
                .update(cx, |editors, cx| editors.run_in_panes(command, window, cx)),
            // The focus is back in the grid or the text, whose handlers take it from there.
            Some(AppCommand::Grid(command)) => window.dispatch_action(command.action(), cx),
            Some(AppCommand::Edit(command)) => window.dispatch_action(command.action(), cx),
            None => self.explorer.update(cx, |explorer, cx| {
                if let Some(node) = explorer.selected_node(cx).cloned() {
                    explorer.run_command(command, &node, window, cx);
                } else if runs_on_database(command)
                    && let Some(source) = explorer.selected_database(cx)
                {
                    explorer.run_on_database(command, source, window, cx);
                }
            }),
        }
    }
}

impl EventEmitter<CloseProjectRequested> for PaletteHost {}
impl EventEmitter<QuitRequested> for PaletteHost {}
impl EventEmitter<ToolWindowRequested> for PaletteHost {}

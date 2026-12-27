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
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::*;

use crate::console::{
    ConsolePanel, DuplicateLine, Find, JoinLines, Replace, ToggleCase, ToggleLineComment,
};
use crate::editor_area::EditorArea;
use crate::explorer::{ExplorerPanel, Node};
use crate::grid;
use crate::layouts::Layouts;
pub use keys::{CONTEXT, OpenCommands, OpenObjects, OpenSettings, bind_keys};
pub(crate) use results::command_row;
use results::{AppCommand, Available, Targets};
pub(crate) use view::restart_highlight;
use view::{Palette, PaletteEvent};

const WIDTH: Pixels = px(640.);
const TOP: Pixels = px(96.);

/// Close project was chosen; the window does it.
pub struct CloseProjectRequested;

/// Opens the palette and does what is chosen in it.
pub struct PaletteHost {
    dock_area: Entity<DockArea>,
    explorer: Entity<ExplorerPanel>,
    editors: Entity<EditorArea>,
    layouts: Entity<Layouts>,
    can_close_project: bool,
    /// Command ids, the latest used first. Kept only while the window lives: where
    /// the app's local store is, is undecided.
    recent: Vec<&'static str>,
    open: Option<(DialogId, Subscription)>,
}

impl PaletteHost {
    pub fn new(
        dock_area: Entity<DockArea>,
        explorer: Entity<ExplorerPanel>,
        editors: Entity<EditorArea>,
        layouts: Entity<Layouts>,
        can_close_project: bool,
    ) -> Self {
        Self {
            dock_area,
            explorer,
            editors,
            layouts,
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
        let focus = window.focused(cx);
        let rows = focus.is_some_and(|focus| grid::takes_row_commands(&focus, window, cx));
        let available = self.available(rows, cx);
        let palette = cx.new(|cx| Palette::new(query, explorer, recent, available, window, cx));
        let events = cx.subscribe_in(&palette, window, Self::chosen);
        let view = palette.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(WIDTH)
                .margin_top(TOP)
                .p_0()
                .close_button(false)
                .child(view.clone())
        });
        palette.focus_handle(cx).focus(window, cx);
        self.open = Some((dialog, events));
    }

    fn available(&self, rows: bool, cx: &App) -> Available {
        Available {
            rows,
            console: self.editors.read(cx).active_console().is_some(),
            layouts: self.layouts.read(cx).available(),
            project: self.can_close_project,
        }
    }

    /// Whether the palette would offer `command` as enabled now; `rows` says whether
    /// the focus is in the grid of an open table.
    pub fn can_run(&self, command: &Command, rows: bool, cx: &App) -> bool {
        let explorer = self.explorer.read(cx);
        Targets {
            node: explorer.selected_node(cx),
            engine: explorer.engine(),
            available: self.available(rows, cx),
        }
        .accept(command)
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
            PaletteEvent::Reveal(node) => self.reveal(node, window, cx),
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
        match AppCommand::of(command) {
            Some(AppCommand::Execute) => self.in_console(window, cx, ConsolePanel::execute),
            Some(AppCommand::ToggleLineComment) => self.in_console(window, cx, |console, w, cx| {
                console.toggle_line_comment(&ToggleLineComment, w, cx)
            }),
            Some(AppCommand::DuplicateLine) => self.in_console(window, cx, |console, w, cx| {
                console.duplicate(&DuplicateLine, w, cx)
            }),
            Some(AppCommand::JoinLines) => self.in_console(window, cx, |console, w, cx| {
                console.join_lines(&JoinLines, w, cx)
            }),
            Some(AppCommand::ToggleCase) => self.in_console(window, cx, |console, w, cx| {
                console.toggle_case(&ToggleCase, w, cx)
            }),
            Some(AppCommand::Find) => {
                self.in_console(window, cx, |console, w, cx| console.find(&Find, w, cx))
            }
            Some(AppCommand::Replace) => self.in_console(window, cx, |console, w, cx| {
                console.replace(&Replace, w, cx)
            }),
            Some(AppCommand::Settings) => self
                .editors
                .update(cx, |editors, cx| editors.open_settings(window, cx)),
            Some(AppCommand::CloseProject) => cx.emit(CloseProjectRequested),
            Some(AppCommand::FindObject) => self.open("@", window, cx),
            Some(AppCommand::FindAction) => self.open("", window, cx),
            Some(AppCommand::Layout(command)) => self
                .layouts
                .update(cx, |layouts, cx| layouts.run(command, window, cx)),
            // The focus is back in the grid, whose handlers take it from there.
            Some(AppCommand::Rows(rows)) => window.dispatch_action(rows.action(), cx),
            None => self.explorer.update(cx, |explorer, cx| {
                if let Some(node) = explorer.selected_node(cx).cloned() {
                    explorer.run_command(command, &node, window, cx);
                }
            }),
        }
    }

    /// Runs `does` on the active console, which takes the focus: the keys that follow,
    /// such as undo, are meant for it.
    fn in_console(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        does: impl FnOnce(&mut ConsolePanel, &mut Window, &mut Context<ConsolePanel>),
    ) {
        let Some(console) = self.editors.read(cx).active_console().cloned() else {
            return;
        };
        console.focus_handle(cx).focus(window, cx);
        console.update(cx, |console, cx| does(console, window, cx));
    }

    fn reveal(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |area, cx| {
            // A zoomed panel covers the docks.
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(DockPlacement::Left) {
                area.toggle_dock(DockPlacement::Left, window, cx);
            }
        });
        self.explorer
            .update(cx, |explorer, cx| explorer.reveal(node, window, cx));
    }
}

impl EventEmitter<CloseProjectRequested> for PaletteHost {}

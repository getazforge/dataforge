//! The consoles open as tabs in the editor area, the centre of the dock area, and
//! the tab groups they are split into. The data sources, settings and table designer
//! tabs sit among them.

mod active;
mod batch;
mod closing;
mod closing_window;
mod data_sources;
mod designer_tabs;
mod file_dialog;
mod files;
#[cfg(test)]
pub(crate) mod files_tests;
mod panel_tab;
mod reopen;
mod restore;
mod saved;
mod settings_tab;
mod sources;
#[cfg(test)]
mod sources_tests;
mod tab_list;
mod tab_menu;
#[cfg(test)]
mod tab_menu_tests;
mod tab_title;
#[cfg(test)]
mod tests;
mod usages;

use std::collections::BTreeMap;
use std::path::PathBuf;

use df_core::workspace::{QueryFileStore, QueryHistory};
use gpui_kit::component::dock::{
    DockArea, DockPlacement, InsertTarget, NodeId, PaneRef, Panel, PanelId, panel_handle,
};
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{Placement, WindowExt};
use gpui_kit::*;

use crate::backend::{Backend, Sources};
use crate::console::{
    CloseRequested, ConsolePanel, Displayed, Reveal, Script, ShowObject, ShowOutput, SourceChosen,
};
use crate::explorer::{ExplorerPanel, Node};
use crate::output::{ConsoleOutput, OutputPanel};
use crate::preferences;
use crate::usages::UsagesDialog;

pub use files::FilesChanged;
pub(crate) use tab_list::tab_list;
pub(crate) use tab_title::TabTitle;

/// Opens, closes and splits consoles, and knows which one is active: the one that
/// had focus last. The output dock shows the active console's output.
pub struct EditorArea {
    dock_area: Entity<DockArea>,
    sources: Entity<Sources>,
    output: Entity<OutputPanel>,
    /// Whose loaded schemas the consoles judge their SQL by.
    explorer: Entity<ExplorerPanel>,
    /// What every console records its runs into.
    history: Entity<QueryHistory>,
    consoles: BTreeMap<u64, Console>,
    active: Option<u64>,
    next_number: u64,
    /// Listens to the dialog asking about a console's open transaction.
    closing: Option<Subscription>,
    /// Listens to the dialog asking whether to disconnect a source.
    disconnecting: Option<Subscription>,
    /// Where the data sources are saved; without it they are read-only.
    config_dir: Option<PathBuf>,
    data_sources: Option<data_sources::Tab>,
    settings_tab: Option<settings_tab::Tab>,
    designers: Vec<designer_tabs::Tab>,
    /// The tabs being closed together.
    batch: batch::Batch,
    closed: Vec<reopen::ClosedTab>,
    /// The last list of usages opened.
    usages: Option<UsagesDialog>,
    /// The project's query files; `None` without a configuration folder.
    files: Option<QueryFileStore>,
    _source_events: Subscription,
}

struct Console {
    panel: Entity<ConsolePanel>,
    /// The query file it edits.
    file: Option<files::OpenFile>,
    _subscriptions: [Subscription; 10],
}

/// The text of a console changed, or its data source.
pub struct TextEdited;

impl EventEmitter<TextEdited> for EditorArea {}

/// A tab group as the dock area holds it.
struct Group {
    node: NodeId,
    tabs: Vec<PanelId>,
    displayed: Option<PanelId>,
}

impl EditorArea {
    /// Starts without consoles: see [`Self::open_saved`].
    pub fn new(
        dock_area: Entity<DockArea>,
        sources: Entity<Sources>,
        output: Entity<OutputPanel>,
        explorer: Entity<ExplorerPanel>,
        config_dir: Option<PathBuf>,
        history: Entity<QueryHistory>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _source_events: cx.subscribe(&sources, Self::follow_sources),
            dock_area,
            sources,
            output,
            explorer,
            history,
            consoles: BTreeMap::new(),
            active: None,
            next_number: 1,
            closing: None,
            disconnecting: None,
            config_dir,
            data_sources: None,
            settings_tab: None,
            designers: Vec::new(),
            batch: Default::default(),
            closed: Vec::new(),
            usages: None,
            files: None,
        }
    }

    /// Where query files are kept.
    pub fn with_files(mut self, files: Option<QueryFileStore>) -> Self {
        self.files = files;
        self
    }

    /// Whether no tab of any kind is open.
    pub fn is_empty(&self, cx: &App) -> bool {
        self.groups(cx).iter().all(|group| group.tabs.is_empty())
    }

    pub fn history(&self) -> &Entity<QueryHistory> {
        &self.history
    }

    pub fn active_console(&self) -> Option<&Entity<ConsolePanel>> {
        let console = self.consoles.get(&self.active?)?;
        Some(&console.panel)
    }

    /// Whether the active console has a tab beside it to leave behind.
    pub fn can_split(&self, cx: &App) -> bool {
        self.active_group(cx)
            .is_some_and(|group| group.tabs.len() > 1)
    }

    /// Adds a console as the last tab of the active group, on the source selected in the
    /// explorer.
    pub fn open_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.explorer.read(cx).current(cx);
        self.open_console_on(source, window, cx);
    }

    pub fn open_console_on(
        &mut self,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let number = self.add(None, source, window, cx);
        self.focus(number, window, cx);
    }

    /// Adds a console on `source` that holds `script`; nothing runs.
    pub fn open_script(
        &mut self,
        script: Script,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let number = self.add(Some(script), source, window, cx);
        // A script arrives on its own time, and must not take the keyboard from a
        // dialog opened meanwhile.
        if window.has_active_dialog(cx) {
            self.activate(Some(number), cx);
        } else {
            self.focus(number, window, cx);
        }
    }

    /// Logs something that failed outside any run among the messages of the active
    /// console, and puts them on screen.
    pub fn log_failure(
        &mut self,
        what: String,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let output = match self.active_console() {
            Some(console) => console.read(cx).output().clone(),
            // With every console closed, a log of its own until one is opened.
            None => {
                let backend = self.source(cx);
                let output = cx.new(|cx| ConsoleOutput::new(backend, window, cx));
                self.output
                    .update(cx, |panel, cx| panel.show_console(Some(output.clone()), cx));
                output
            }
        };
        output.update(cx, |output, cx| {
            output.await_run(what, std::future::ready(Err(error)), cx)
        });
        self.reveal_output(window, cx);
    }

    /// Creates a console in the active group, without activating it.
    fn add(
        &mut self,
        script: Option<Script>,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let number = self.next_number;
        let panel = self.create(number, script, source, window, cx);
        self.dock_tab(panel, window, cx);
        number
    }

    /// Adds `panel` as the last tab of the active group.
    fn dock_tab<P: Panel>(
        &mut self,
        panel: Entity<P>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_group = self.active_group(cx).map(|group| group.node);
        let first_group = self.groups(cx).into_iter().next();
        let id = PanelId::from(panel.entity_id());
        self.offer_tab_menu(cx);

        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            // The area only adds to its first group; a move takes it from there.
            area.add_panel_view(panel_handle(panel), DockPlacement::Center, None, window, cx);
            let (Some(node), Some(first)) = (active_group, first_group) else {
                return;
            };
            if node == first.node {
                return;
            }
            let target = InsertTarget::Tabs {
                node,
                ix: None,
                activate: true,
            };
            area.move_panel(id, target, window, cx);
            if let Some(displayed) = first.displayed {
                area.select_panel(displayed, window, cx);
            }
        });
    }

    /// Moves the active console into a new group beside its own.
    pub fn split(&mut self, placement: Placement, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(number), Some(group)) = (self.active, self.active_group(cx)) else {
            return;
        };
        let Some(id) = self.panel_id(number) else {
            return;
        };
        // A lone tab has no group to leave behind.
        if group.tabs.len() < 2 {
            return;
        }
        let target = InsertTarget::Split {
            node: group.node,
            placement,
            size: None,
        };
        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            area.move_panel(id, target, window, cx);
        });
        self.focus(number, window, cx);
    }

    /// Removes a console and ends its session; a group left without tabs goes, and
    /// its split with it.
    fn remove(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.panel_id(number) else {
            return;
        };
        let group = self.groups(cx).into_iter().find(|g| g.tabs.contains(&id));
        self.remember_console(number, cx);
        let Some(console) = self.consoles.remove(&number) else {
            return;
        };
        console.panel.read(cx).end();
        self.dock_area
            .update(cx, |area, cx| area.remove_panel(console.panel, window, cx));
        if self.active == Some(number) {
            self.activate_displayed(group.map(|group| group.node), cx);
        }
        cx.notify();
    }

    fn create(
        &mut self,
        number: u64,
        script: Option<Script>,
        source: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ConsolePanel> {
        self.explorer
            .update(cx, |explorer, cx| explorer.touch(source.key(), cx));
        let history = self.history.clone();
        let explorer = self.explorer.clone();
        let panel =
            cx.new(|cx| ConsolePanel::new(number, script, source, history, explorer, window, cx));
        let new_tabs = preferences::get(cx).open_results_in_new_tab;
        let output = panel.read(cx).output().clone();
        output.update(cx, |output, cx| {
            output.set_results_in_new_tabs(new_tabs, cx)
        });
        let editor = panel.read(cx).editor().clone();
        let focus_handle = panel.focus_handle(cx);
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, move |this, _, cx| {
                this.activate(Some(number), cx)
            }),
            cx.subscribe(&panel, move |this, _, _: &Displayed, cx| {
                this.activate_uncovered(number, cx)
            }),
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe(&editor, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.emit(TextEdited);
                    this.file_edited(number, cx);
                }
            }),
            // The status bar shows the console's transaction.
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, _: &CloseRequested, window, cx| this.close(number, window, cx),
            ),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, _: &ShowOutput, window, cx| this.show_output(number, window, cx),
            ),
            cx.subscribe_in(&panel, window, |this, _, show: &ShowObject, window, cx| {
                this.reveal_object(&show.0, window, cx)
            }),
            cx.subscribe_in(&panel, window, move |this, _, _: &Reveal, window, cx| {
                this.reveal(number, window, cx)
            }),
            cx.subscribe_in(
                &panel,
                window,
                move |this, _, chosen: &SourceChosen, window, cx| {
                    this.choose_source(number, &chosen.0, window, cx)
                },
            ),
        ];
        let console = Console {
            panel: panel.clone(),
            file: None,
            _subscriptions: subscriptions,
        };
        self.consoles.insert(number, console);
        self.next_number = self.next_number.max(number + 1);
        panel
    }

    fn focus(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(Some(number), cx);
        if let Some(console) = self.consoles.get(&number) {
            console.panel.focus_handle(cx).focus(window, cx);
        }
    }

    /// Brings a console's tab to the front of its group, and its output on screen.
    fn reveal(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.panel_id(number) else {
            return;
        };
        self.reveal_output(window, cx);
        self.dock_area
            .update(cx, |area, cx| area.select_panel(id, window, cx));
        self.focus(number, window, cx);
    }

    /// Selects an object in the explorer, opening its dock when it is closed.
    pub fn reveal_object(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        self.show_explorer(window, cx);
        self.explorer
            .update(cx, |explorer, cx| explorer.reveal(node, window, cx));
    }

    /// Opens the explorer's dock when it is closed.
    pub fn show_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |area, cx| {
            // A zoomed panel covers the docks.
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(DockPlacement::Left) {
                area.toggle_dock(DockPlacement::Left, window, cx);
            }
        });
    }

    /// Puts a console's output on screen, opening the output dock when it is closed.
    fn show_output(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(Some(number), cx);
        self.reveal_output(window, cx);
    }

    /// Brings the console's output on screen, opening the output dock when it is closed.
    fn reveal_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output.update(cx, |panel, cx| panel.reveal_console(cx));
        self.dock_area.update(cx, |area, cx| {
            // A zoomed panel covers the docks.
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(DockPlacement::Bottom) {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
    }

    fn panel_id(&self, number: u64) -> Option<PanelId> {
        let console = self.consoles.get(&number)?;
        Some(PanelId::from(console.panel.entity_id()))
    }

    fn number_of(&self, id: PanelId) -> Option<u64> {
        self.consoles
            .keys()
            .copied()
            .find(|number| self.panel_id(*number) == Some(id))
    }

    fn active_group(&self, cx: &App) -> Option<Group> {
        let id = self.panel_id(self.active?)?;
        self.groups(cx)
            .into_iter()
            .find(|group| group.tabs.contains(&id))
    }

    /// The editor area's tab groups, left to right and top to bottom.
    fn groups(&self, cx: &App) -> Vec<Group> {
        let mut groups = Vec::new();
        if let Some(tree) = self.dock_area.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, active_ix } = node.kind() {
                    groups.push(Group {
                        node: node.id(),
                        tabs: panels.to_vec(),
                        displayed: panels.get(active_ix).copied(),
                    });
                }
            });
        }
        groups
    }
}

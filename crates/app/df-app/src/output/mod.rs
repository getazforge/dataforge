//! The output dock: the focused console's messages, results and plan, the table and the
//! key opened from the explorer, and the open sessions.

mod compare;
mod console;
pub(crate) mod log;
mod plan;
#[cfg(test)]
mod result_tabs_tests;
#[cfg(test)]
mod selection_tests;
mod tabs;
#[cfg(test)]
pub(crate) mod tests;

use df_core::import::ImportReport;
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::tab::Tab;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, KeyAt, Opener, SourceEvent, SourceKey, Sources};
use crate::data_transfer::DiffView;
pub use crate::grid::TableName;
use crate::grid::{GridPanel, SelectionSummary};
use crate::key_viewer::KeyViewer;
use crate::sessions::SessionsPanel;
use crate::transfer::{RefusedRows, ToolOutput};
pub use console::{ConsoleOutput, View};

/// What is on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// The focused console's output.
    Console,
    Table,
    Key,
    /// The last compare.
    Diff,
    /// The rows the last import skipped.
    Refused,
    /// What one of the tools that ran says.
    Tool(EntityId),
    /// Those open on every source.
    Sessions,
}

/// A table, a key, a compare, the rows an import skipped or a tool's output were opened, and
/// show once the dock is open.
pub struct Opened;

pub struct OutputPanel {
    focus_handle: FocusHandle,
    /// The focused console's output, and the watch that redraws its tabs.
    console: Option<(Entity<ConsoleOutput>, Subscription)>,
    table: Entity<GridPanel>,
    key: Entity<KeyViewer>,
    diff: Option<Entity<DiffView>>,
    refused: Option<Entity<RefusedRows>>,
    /// One for each run, the oldest first.
    tools: Vec<Entity<ToolOutput>>,
    sessions: Option<Entity<SessionsPanel>>,
    shown: Shown,
    _source_events: Subscription,
}

impl OutputPanel {
    pub fn new(sources: &Entity<Sources>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Whatever is opened brings its own source.
        let backend = sources.read(cx).first();
        let table = cx.new(|cx| GridPanel::new(backend.clone(), window, cx));
        cx.observe(&table, |_, _, cx| cx.notify()).detach();
        Self {
            focus_handle: cx.focus_handle(),
            console: None,
            table,
            key: cx.new(|cx| KeyViewer::new(backend, window, cx)),
            diff: None,
            refused: None,
            tools: Vec::new(),
            sessions: None,
            shown: Shown::Console,
            _source_events: cx.subscribe(sources, Self::follow_source),
        }
    }

    /// A table or a key read on a session that has ended is not shown as if it could go on.
    /// The table is read again when its source was only changed.
    fn follow_source(
        &mut self,
        sources: Entity<Sources>,
        event: &SourceEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SourceEvent::Ended { key, reopen } => {
                let listed = sources.read(cx).iter().any(|source| source.key() == *key);
                if !(*reopen && listed) {
                    self.session_closed(*key, Opener::Table, cx);
                } else if self.table_is_on(*key, cx) {
                    self.table.update(cx, |grid, cx| grid.source_changed(cx));
                }
                self.session_closed(*key, Opener::Keys, cx);
            }
            // The tabs name the source.
            SourceEvent::Listed => cx.notify(),
        }
    }

    fn table_is_on(&self, key: SourceKey, cx: &App) -> bool {
        let open = self.table_opened(cx);
        open.is_some_and(|open| open.source.key() == key)
    }

    /// The table or the key read on the session that `opener` had on the source says that
    /// it is disconnected.
    pub fn session_closed(&mut self, key: SourceKey, opener: Opener, cx: &mut Context<Self>) {
        let viewer = self.key.read(cx);
        let key_is_on_it = viewer.key_name().is_some() && viewer.source().key() == key;
        match opener {
            Opener::Table if self.table_is_on(key, cx) => {
                self.table.update(cx, |grid, cx| grid.disconnected(cx));
            }
            Opener::Keys if key_is_on_it => {
                self.key.update(cx, |viewer, cx| viewer.disconnected(cx));
            }
            _ => {}
        }
    }

    pub fn sessions(&self) -> Option<&Entity<SessionsPanel>> {
        self.sessions.as_ref()
    }

    pub fn show_sessions(&mut self, sessions: Entity<SessionsPanel>, cx: &mut Context<Self>) {
        self.sessions = Some(sessions);
        self.opened(Shown::Sessions, cx);
    }

    #[cfg(test)]
    pub fn console(&self) -> Option<&Entity<ConsoleOutput>> {
        self.console.as_ref().map(|(output, _)| output)
    }

    #[cfg(test)]
    pub fn grid(&self) -> &Entity<GridPanel> {
        &self.table
    }

    #[cfg(test)]
    pub fn table_selected(&self) -> bool {
        self.shown == Shown::Table
    }

    /// The key viewer, while it is on screen.
    #[cfg(test)]
    pub fn key(&self) -> Option<&Entity<KeyViewer>> {
        (self.shown == Shown::Key).then_some(&self.key)
    }

    /// The selected cells of the grid on screen in numbers, when they are several.
    pub fn selection_summary(&self, cx: &App) -> Option<SelectionSummary> {
        match self.shown {
            Shown::Table => self.table.read(cx).selection_summary().cloned(),
            Shown::Key | Shown::Diff | Shown::Refused | Shown::Sessions | Shown::Tool(_) => None,
            Shown::Console => {
                let (console, _) = self.console.as_ref()?;
                console.read(cx).selection_summary(cx)
            }
        }
    }

    /// Follows the focus: another console's output replaces what is on screen.
    pub fn show_console(&mut self, output: Option<Entity<ConsoleOutput>>, cx: &mut Context<Self>) {
        let shown = self.console.as_ref().map(|(shown, _)| shown.entity_id());
        if shown == output.as_ref().map(Entity::entity_id) {
            return;
        }
        self.console = output.map(|output| {
            let subscription = cx.observe(&output, |_, _, cx| cx.notify());
            (output, subscription)
        });
        self.shown = self.first_open(cx);
        cx.notify();
    }

    /// What to show when nothing was chosen: with no console, whatever else is open.
    fn first_open(&self, cx: &App) -> Shown {
        if self.console.is_some() {
            Shown::Console
        } else if self.table.read(cx).table_name(cx).is_some() {
            Shown::Table
        } else if self.key.read(cx).key_name().is_some() {
            Shown::Key
        } else if self.diff.is_some() {
            Shown::Diff
        } else if self.refused.is_some() {
            Shown::Refused
        } else if let Some(tool) = self.tools.last() {
            Shown::Tool(tool.entity_id())
        } else if self.sessions.is_some() {
            Shown::Sessions
        } else {
            Shown::Console
        }
    }

    /// Brings the console's output back over the table, as a run does.
    pub fn reveal_console(&mut self, cx: &mut Context<Self>) {
        self.shown = Shown::Console;
        cx.notify();
    }

    pub fn open_table(
        &mut self,
        source: Backend,
        schema: &str,
        table: &str,
        cx: &mut Context<Self>,
    ) {
        let to = TableName {
            source,
            schema: schema.to_owned(),
            table: table.to_owned(),
        };
        self.table.update(cx, |grid, cx| grid.open_table(to, cx));
        self.opened(Shown::Table, cx);
    }

    /// Opens the rows of the table that `filter` selects.
    pub fn open_filtered(&mut self, to: TableName, filter: String, cx: &mut Context<Self>) {
        self.table
            .update(cx, |grid, cx| grid.open_filtered(to, filter, cx));
        self.opened(Shown::Table, cx);
    }

    /// Lists the rows an import of `file` skipped, in place of the last one's.
    pub fn show_refused(
        &mut self,
        file: &str,
        report: &ImportReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refused = Some(cx.new(|cx| RefusedRows::new(file, report, window, cx)));
        self.opened(Shown::Refused, cx);
    }

    /// Shows what a tool says while it runs, in a tab of its own.
    pub fn show_tool(&mut self, tool: Entity<ToolOutput>, cx: &mut Context<Self>) {
        let shown = Shown::Tool(tool.entity_id());
        self.tools.push(tool);
        self.opened(shown, cx);
    }

    /// Closes the compare, the skipped rows, the sessions or a tool's output; the tool goes on.
    fn close(&mut self, shown: Shown, cx: &mut Context<Self>) {
        match shown {
            Shown::Diff => self.diff = None,
            Shown::Refused => self.refused = None,
            Shown::Tool(id) => self.tools.retain(|tool| tool.entity_id() != id),
            Shown::Sessions => self.sessions = None,
            Shown::Console | Shown::Table | Shown::Key => return,
        }
        if self.shown == shown {
            self.shown = self.first_open(cx);
        }
        cx.notify();
    }

    fn opened(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        cx.emit(Opened);
        cx.notify();
    }

    /// The table on screen in the grid.
    pub fn table_opened<'a>(&self, cx: &'a App) -> Option<&'a TableName> {
        self.table.read(cx).open(cx)
    }

    /// The table with changes that are not on the server yet.
    pub fn unsent_table<'a>(&self, cx: &'a App) -> Option<&'a TableName> {
        let unsent = self.table.read(cx).has_unsent_changes(cx);
        self.table_opened(cx).filter(|_| unsent)
    }

    pub fn open_key(&mut self, source: Backend, at: KeyAt, cx: &mut Context<Self>) {
        self.key.update(cx, |key, cx| key.open(source, at, cx));
        self.opened(Shown::Key, cx);
    }
}

fn tab(icon: IconName, label: impl Into<SharedString>) -> Tab {
    Tab::new()
        .prefix(Icon::new(icon).small().mr_1p5())
        .label(label)
}

impl EventEmitter<PanelEvent> for OutputPanel {}

impl EventEmitter<Opened> for OutputPanel {}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for OutputPanel {
    fn panel_name(&self) -> &'static str {
        "OutputPanel"
    }
}

impl Panel for OutputPanel {
    /// The tabs share the row of the dock's own buttons.
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_tabs = self.console.is_some()
            || self.table.read(cx).table_name(cx).is_some()
            || self.key.read(cx).key_name().is_some()
            || self.diff.is_some()
            || self.refused.is_some()
            || self.sessions.is_some()
            || !self.tools.is_empty();
        h_flex()
            .gap_4()
            .text_sm()
            .child(div().flex_none().child("Output"))
            // The tab bar's own line ends with it, so it is laid under the panel's.
            .children(has_tabs.then(|| {
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .top(px(1.))
                    .child(self.tabs(cx).pb(px(1.)))
            }))
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.shown {
            Shown::Table => Some(self.table.clone().into_any_element()),
            Shown::Key => Some(self.key.clone().into_any_element()),
            Shown::Diff => self.diff.clone().map(IntoElement::into_any_element),
            Shown::Refused => self.refused.clone().map(IntoElement::into_any_element),
            Shown::Tool(id) => {
                let tool = self.tools.iter().find(|tool| tool.entity_id() == id);
                tool.cloned().map(IntoElement::into_any_element)
            }
            Shown::Sessions => self.sessions.clone().map(IntoElement::into_any_element),
            Shown::Console => self
                .console
                .as_ref()
                .map(|(output, _)| output.clone().into_any_element()),
        };
        v_flex()
            .id("output")
            .test_support()
            .size_full()
            // Under the whole row of tabs, the dock's own buttons included.
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_h_0().children(body))
    }
}

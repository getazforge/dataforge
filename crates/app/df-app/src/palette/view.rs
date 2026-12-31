//! The palette's content: the search field over its results. It runs nothing, and
//! says what was chosen.

use df_core::commands::Command as RegisteredCommand;
use gpui_kit::component::command::{Command, CommandGroup, CommandState};
use gpui_kit::component::input::{Enter, Escape};
use gpui_kit::*;

use super::results::{Available, OBJECTS_PREFIX, Results, Targets};
use crate::explorer::{ExplorerPanel, Node};
use crate::preferences;

const LIST_HEIGHT: Pixels = px(400.);

/// The list keeps the highlight by position. An empty group before every other search
/// moves the positions, so that each query starts at its first result. Call it before
/// adding the results, with the number of queries searched so far.
pub(crate) fn restart_highlight(command: Command, searches: usize) -> Command {
    if searches % 2 == 1 {
        command.group(CommandGroup::new())
    } else {
        command
    }
}

pub enum PaletteEvent {
    Run(&'static RegisteredCommand),
    Reveal(Node),
    OpenData(Node),
    Dismiss,
}

pub struct Palette {
    explorer: Entity<ExplorerPanel>,
    state: Entity<CommandState>,
    /// Command ids, the latest used first.
    recent: Vec<&'static str>,
    available: Available,
    query: SharedString,
    results: Results,
    /// Queries searched so far.
    searches: usize,
    _explorer_changes: Subscription,
}

impl Palette {
    pub fn new(
        query: &'static str,
        explorer: Entity<ExplorerPanel>,
        recent: Vec<&'static str>,
        available: Available,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |state, cx| state.set_query(query, window, cx));
        // A listing that arrives while the palette is open shows up in it.
        let explorer_changes = cx.observe(&explorer, |this, _, cx| this.refresh(cx));
        let mut this = Self {
            explorer,
            state,
            recent,
            available,
            query: query.into(),
            results: Results::Commands(Vec::new()),
            searches: 0,
            _explorer_changes: explorer_changes,
        };
        this.refresh(cx);
        this
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_owned().into();
        self.searches += 1;
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let explorer = self.explorer.read(cx);
        let targets = Targets {
            node: explorer.selected_node(cx),
            explorer,
            available: self.available,
        };
        self.results =
            Results::search(&self.query, &self.recent, &targets, preferences::keymap(cx));
        cx.notify();
    }

    fn confirm(&mut self, row: usize, cx: &mut Context<Self>) {
        let event = match &self.results {
            Results::Commands(found) => found
                .get(row)
                .filter(|found| found.enabled)
                .map(|found| PaletteEvent::Run(found.command)),
            Results::Objects(found) => found
                .get(row)
                .map(|found| PaletteEvent::Reveal(found.node.clone())),
        };
        if let Some(event) = event {
            cx.emit(event);
        }
    }

    /// Ctrl+Enter, which the field reports as its secondary Enter.
    fn open_data(&mut self, enter: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        let Results::Objects(found) = &self.results else {
            return;
        };
        if !enter.secondary {
            return;
        }
        cx.stop_propagation();
        let selected = self.state.read(cx).selected_index();
        let node = selected.and_then(|index| Some(&found.get(index.row)?.node));
        if let Some(node) = node.filter(|node| node.opens()) {
            cx.emit(PaletteEvent::OpenData(node.clone()));
        }
    }

    /// Escape closes at once, where the list alone would first clear the query.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(PaletteEvent::Dismiss);
    }
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (on_query, on_confirm) = (cx.entity().downgrade(), cx.entity().downgrade());
        let mut command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .max_h(LIST_HEIGHT)
            .placeholder("Search")
            .on_query(move |query, _, cx| {
                // The palette is gone only once its dialog closed.
                let _ = on_query.update(cx, |this, cx| this.search(query, cx));
            })
            .on_confirm(move |index, _, cx| {
                let _ = on_confirm.update(cx, |this, cx| this.confirm(index.row, cx));
            });
        // Before a name is typed there is nothing to say was not found.
        if self.query.starts_with(OBJECTS_PREFIX) && self.query.len() == 1 {
            command = command.empty(|_, _, _| div());
        }
        command = restart_highlight(command, self.searches);
        div()
            .capture_action(cx.listener(Self::dismiss))
            .capture_action(cx.listener(Self::open_data))
            .child(command.group(CommandGroup::new().items(self.results.items())))
    }
}

//! The two panes the editor area can be split into. A split shows the active console in
//! both; any other tab is in one of them, and can go to the other.

use df_core::commands::Command;
use df_core::workspace::SavedSplit;
use gpui_kit::component::Placement;
use gpui_kit::component::dock::{DockPlacement, InsertTarget, NodeId, PaneRef, PanelId};
use gpui_kit::*;

use super::{Console, EditorArea};
use crate::console::{CloseRequested, Displayed, SecondView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneCommand {
    SplitRight,
    SplitDown,
    Move,
}

impl PaneCommand {
    pub fn of(command: &Command) -> Option<Self> {
        match command.id() {
            "split_right" => Some(Self::SplitRight),
            "split_down" => Some(Self::SplitDown),
            "move_to_other_pane" => Some(Self::Move),
            _ => None,
        }
    }
}

/// What can be done with a tab.
#[derive(Clone, Copy, Default)]
pub struct Available {
    split: bool,
    /// There is another pane, which does not show the tab's console yet.
    moves: bool,
}

impl Available {
    pub fn accepts(self, command: PaneCommand) -> bool {
        match command {
            PaneCommand::SplitRight | PaneCommand::SplitDown => self.split,
            PaneCommand::Move => self.moves,
        }
    }
}

/// The second view of a console, in the pane its own tab is not in.
pub(super) struct Second {
    pub(super) panel: Entity<SecondView>,
    _subscriptions: [Subscription; 4],
}

impl Console {
    pub(super) fn first_id(&self) -> PanelId {
        PanelId::from(self.panel.entity_id())
    }

    pub(super) fn second_id(&self) -> Option<PanelId> {
        let second = self.second.as_ref()?;
        Some(PanelId::from(second.panel.entity_id()))
    }

    pub(super) fn has_tab(&self, id: PanelId) -> bool {
        self.first_id() == id || self.second_id() == Some(id)
    }

    /// The tab of the view the user was in last.
    pub(super) fn tab(&self, cx: &App) -> PanelId {
        let first = self.first_id();
        let Some(second) = &self.second else {
            return first;
        };
        let in_second = self.panel.read(cx).editor() == second.panel.read(cx).editor();
        self.second_id().filter(|_| in_second).unwrap_or(first)
    }

    /// Has the console's commands act on the view of the tab `id`.
    pub(super) fn look_at(&self, id: PanelId, cx: &mut App) {
        let second = self.second.as_ref().filter(|_| self.first_id() != id);
        let view = match second {
            Some(second) => second.panel.read(cx).editor(),
            None => self.panel.read(cx).first_editor(),
        };
        let view = view.clone();
        self.panel.update(cx, |panel, cx| panel.look_at(&view, cx));
    }
}

/// A pane of its own next to `node`.
fn beside(node: NodeId, placement: Placement) -> InsertTarget {
    InsertTarget::Split {
        node,
        placement,
        size: None,
    }
}

/// The last tab of the pane `node`.
fn last_in(node: NodeId, activate: bool) -> InsertTarget {
    InsertTarget::Tabs {
        node,
        ix: None,
        activate,
    }
}

impl EditorArea {
    /// What can be done with the active tab.
    pub fn panes(&self, cx: &App) -> Available {
        let active = self.active.and_then(|number| self.panel_id(number, cx));
        active.map_or_else(Available::default, |id| self.panes_of(id, cx))
    }

    pub(super) fn panes_of(&self, id: PanelId, cx: &App) -> Available {
        let console = self.consoles.values().find(|console| console.has_tab(id));
        let split = self.groups(cx).len() > 1;
        console.map_or_else(Available::default, |console| Available {
            split: !split,
            moves: split && console.second.is_none(),
        })
    }

    /// Does `command` with the active tab.
    pub fn run_in_panes(
        &mut self,
        command: PaneCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.active.and_then(|number| self.panel_id(number, cx)) {
            self.run_on_tab(command, id, window, cx);
        }
    }

    pub(super) fn run_on_tab(
        &mut self,
        command: PaneCommand,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panes_of(id, cx).accepts(command) {
            return;
        }
        let Some(number) = self.number_of(id) else {
            return;
        };
        let groups = self.groups(cx);
        let node = |has_it| {
            let mut groups = groups.iter();
            let group = groups.find(|group| group.tabs.contains(&id) == has_it);
            group.map(|group| group.node)
        };
        let target = match command {
            PaneCommand::SplitRight => node(true).map(|node| beside(node, Placement::Right)),
            PaneCommand::SplitDown => node(true).map(|node| beside(node, Placement::Bottom)),
            PaneCommand::Move => node(false).map(|node| last_in(node, true)),
        };
        let Some(target) = target else {
            return;
        };
        if command == PaneCommand::Move {
            self.dock_area.update(cx, |area, cx| {
                area.set_zoomed_out(window, cx);
                area.move_panel(id, target, window, cx);
            });
        } else {
            self.show_twice(number, target, window, cx);
        }
        self.focus(number, window, cx);
    }

    /// Opens the console's second view at `target`.
    fn show_twice(
        &mut self,
        number: u64,
        target: InsertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(console) = self.consoles.get_mut(&number) else {
            return;
        };
        let view = console
            .panel
            .update(cx, |panel, cx| panel.split(window, cx));
        let id = PanelId::from(view.entity_id());
        let editor = view.read(cx).editor().clone();
        let subscriptions = [
            cx.on_focus_in(&view.focus_handle(cx), window, move |this, _, cx| {
                this.activate(Some(number), cx)
            }),
            cx.subscribe(&view, move |this, _, _: &Displayed, cx| {
                this.activate_uncovered(id, cx)
            }),
            // The status bar shows its caret.
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, _, _: &CloseRequested, window, cx| {
                    this.close_tab(id, window, cx);
                },
            ),
        ];
        console.second = Some(Second {
            panel: view.clone(),
            _subscriptions: subscriptions,
        });
        self.dock(view, Some(target), window, cx);
    }

    /// Closes a tab, and its console with it unless the other pane shows it too. Answers
    /// whether the tab is gone at once: it may have something to ask first.
    pub(super) fn close_tab(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(number) = self.number_of(id) else {
            return self.close_diagram(id, window, cx);
        };
        let shown_twice = self
            .consoles
            .get(&number)
            .is_some_and(|console| console.second.is_some());
        if shown_twice {
            self.close_view(number, id, window, cx);
        } else {
            self.close(number, window, cx);
        }
        shown_twice
    }

    /// Leaves the console with one view, where the one that is not `closed` is.
    fn close_view(
        &mut self,
        number: u64,
        closed: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_in_it = self.panel_id(number, cx) == Some(closed);
        let groups = self.groups(cx);
        let Some(console) = self.consoles.get_mut(&number) else {
            return;
        };
        let Some(Second { panel: second, .. }) = console.second.take() else {
            return;
        };
        let (first, second_id) = (console.first_id(), PanelId::from(second.entity_id()));
        let editor = if closed == first {
            console.panel.read(cx).first_editor().clone()
        } else {
            second.read(cx).editor().clone()
        };
        let had_focus = second.focus_handle(cx).is_focused(window);
        console
            .panel
            .update(cx, |panel, cx| panel.join(&editor, window, cx));
        // The console's own tab takes the place of the second one.
        let place = groups.iter().filter(|_| closed == first).find_map(|group| {
            let ix = group.tabs.iter().position(|tab| *tab == second_id)?;
            Some(InsertTarget::Tabs {
                node: group.node,
                ix: Some(ix),
                activate: group.displayed == Some(second_id),
            })
        });
        self.dock_area.update(cx, |area, cx| {
            if let Some(place) = place {
                area.move_panel(first, place, window, cx);
            }
            area.remove_panel(second, window, cx);
        });
        if self.active != Some(number) {
            return;
        }
        if was_in_it {
            let group = groups.iter().find(|group| group.tabs.contains(&closed));
            self.activate_displayed(group.map(|group| group.node), cx);
        } else if had_focus {
            self.focus(number, window, cx);
        }
    }

    /// How the open tabs are divided, as places in [`Self::open_tabs`]; `None` while they
    /// are in one pane.
    pub fn saved_split(&self, cx: &App) -> Option<SavedSplit> {
        let numbers = self.numbers(cx);
        let places = |tabs: &Vec<PanelId>| {
            let numbers_there = tabs.iter().filter_map(|id| self.number_of(*id));
            numbers_there
                .filter_map(|number| numbers.iter().position(|open| *open == number))
                .collect()
        };
        let [first, second] = self.groups(cx).try_into().ok()?;
        let mut down = false;
        let area = self.dock_area.read(cx);
        area.layout(DockPlacement::Center)?
            .root()
            .walk(&mut |node| {
                if let PaneRef::Split { axis, children, .. } = node.kind()
                    && children.len() == 2
                {
                    down = axis == Axis::Vertical;
                }
            });
        Some(SavedSplit {
            down,
            panes: [places(&first.tabs), places(&second.tabs)],
        })
    }

    /// Divides the tabs, all in one pane, as they were saved. Each pane shows its first.
    pub fn restore_split(
        &mut self,
        split: &SavedSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let numbers = self.numbers(cx);
        // The file may name tabs it does not have.
        let [first, second] = split.panes.each_ref().map(|pane| {
            let open = pane.iter().filter_map(|place| numbers.get(*place).copied());
            open.collect::<Vec<_>>()
        });
        if first.is_empty() {
            return;
        }
        let placement = if split.down {
            Placement::Bottom
        } else {
            Placement::Right
        };
        for number in second {
            let groups = self.groups(cx);
            let Some(console) = self.consoles.get(&number).filter(|c| c.second.is_none()) else {
                continue;
            };
            let id = console.first_id();
            let target = match groups.as_slice() {
                [_, second] => last_in(second.node, false),
                [only] => beside(only.node, placement),
                _ => return,
            };
            if first.contains(&number) {
                self.show_twice(number, target, window, cx);
            } else {
                self.dock_area
                    .update(cx, |area, cx| area.move_panel(id, target, window, cx));
            }
        }
        // The first pane last, where the user goes on.
        for group in self.groups(cx).iter().rev() {
            if let Some(id) = group.tabs.first() {
                self.show_tab(*id, window, cx);
            }
        }
    }
}

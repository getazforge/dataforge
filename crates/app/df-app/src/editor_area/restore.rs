//! Bringing a captured layout back, with each tab mapped to its console.

use std::collections::{BTreeSet, HashMap};

use anyhow::Context as _;
use gpui_kit::component::dock::{
    DockAreaState, PanelInfo, PanelState, panel_handle, register_panel,
};
use gpui_kit::*;

use super::{Console, EditorArea};
use crate::console::{PANEL_NAME, VIEW_NAME};
use crate::diagram_view;

impl EditorArea {
    /// Loads `layout` into the dock area. A console that is still open is reused,
    /// one that is not is opened again under its number, and the rest are closed.
    pub fn restore(
        &mut self,
        mut layout: DockAreaState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        skip_tabs(&mut layout.center);
        self.diagrams.clear();
        // The layout brings back each console's own tab.
        for number in self.numbers(cx) {
            let second = self.consoles.get(&number).and_then(Console::second_id);
            if let Some(id) = second {
                self.close_tab(id, window, cx);
            }
        }
        let mut numbers = BTreeSet::new();
        let docks = [&layout.left_dock, &layout.right_dock, &layout.bottom_dock];
        collect_numbers(&layout.center, &mut numbers)?;
        for dock in docks.into_iter().flatten() {
            collect_numbers(dock.panel(), &mut numbers)?;
        }
        for &number in &numbers {
            if !self.consoles.contains_key(&number) {
                let source = self.explorer.read(cx).current(cx);
                self.create(number, None, source, window, cx);
            }
        }
        self.consoles.retain(|&number, console| {
            let kept = numbers.contains(&number);
            if !kept {
                console.panel.read(cx).end();
            }
            kept
        });

        let panels: HashMap<_, _> = self
            .consoles
            .iter()
            // The registry outlives this load, and must not keep a console alive.
            .map(|(number, console)| (*number, console.panel.downgrade()))
            .collect();
        register_panel(cx, PANEL_NAME, move |context, _, _| {
            #[expect(
                clippy::expect_used,
                reason = "`collect_numbers` rejected a layout with a console that has no number"
            )]
            let number = number_of(context.info()).expect("a console has a number");
            #[expect(
                clippy::expect_used,
                reason = "`consoles` holds every panel while the area loads"
            )]
            let panel = panels[&number].upgrade().expect("the console is open");
            panel_handle(panel)
        });
        self.dock_area
            .update(cx, |area, cx| area.load(layout, window, cx))?;
        self.offer_tab_menu(cx);

        let displayed: Vec<_> = self
            .groups(cx)
            .into_iter()
            .filter_map(|group| group.displayed)
            .filter_map(|id| self.number_of(id))
            .collect();
        match self.active.filter(|number| displayed.contains(number)) {
            Some(number) => self.focus(number, window, cx),
            None => match displayed.first() {
                Some(&number) => self.focus(number, window, cx),
                None => self.activate(None, cx),
            },
        }
        Ok(())
    }
}

/// The tabs that are not brought back: those of version 0.1 that are windows now, the
/// second views of the consoles, and the diagrams.
const SKIPPED: [&str; 5] = [
    "SettingsPanel",
    "DataSourcesPanel",
    "TableDesigner",
    VIEW_NAME,
    diagram_view::PANEL_NAME,
];

/// Takes the [`SKIPPED`] tabs out of the layout. The tab shown stays so, or the one that
/// takes its place is.
fn skip_tabs(state: &mut PanelState) {
    let is_skipped = |child: &PanelState| SKIPPED.contains(&child.panel_name.as_str());
    if let PanelInfo::Tabs { active_index } = &mut state.info {
        let before = state.children.iter().take(*active_index);
        *active_index -= before.filter(|child| is_skipped(child)).count();
        let kept = state.children.iter().filter(|child| !is_skipped(child));
        *active_index = (*active_index).min(kept.count().saturating_sub(1));
    }
    state.children.retain(|child| !is_skipped(child));
    state.children.iter_mut().for_each(skip_tabs);
}

fn number_of(info: &PanelInfo) -> Option<u64> {
    match info {
        PanelInfo::Panel(value) => value.as_u64(),
        _ => None,
    }
}

fn collect_numbers(state: &PanelState, numbers: &mut BTreeSet<u64>) -> anyhow::Result<()> {
    if state.panel_name == PANEL_NAME {
        let number = number_of(&state.info).context("a console in the layout has no number")?;
        numbers.insert(number);
    }
    state
        .children
        .iter()
        .try_for_each(|child| collect_numbers(child, numbers))
}

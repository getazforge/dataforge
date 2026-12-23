//! Bringing a captured layout back, with each tab mapped to its console.

use std::collections::{BTreeSet, HashMap};

use anyhow::Context as _;
use gpui_kit::component::dock::{
    DockAreaState, PanelInfo, PanelState, panel_handle, register_panel,
};
use gpui_kit::*;

use super::EditorArea;
use crate::console::PANEL_NAME;

impl EditorArea {
    /// Loads `layout` into the dock area. A console that is still open is reused,
    /// one that is not is opened again under its number, and the rest are closed.
    pub fn restore(
        &mut self,
        layout: DockAreaState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let mut numbers = BTreeSet::new();
        let docks = [&layout.left_dock, &layout.right_dock, &layout.bottom_dock];
        collect_numbers(&layout.center, &mut numbers)?;
        for dock in docks.into_iter().flatten() {
            collect_numbers(dock.panel(), &mut numbers)?;
        }
        for &number in &numbers {
            if !self.consoles.contains_key(&number) {
                self.create(number, window, cx);
            }
        }
        self.consoles.retain(|number, _| numbers.contains(number));

        let panels: HashMap<_, _> = self
            .consoles
            .iter()
            .map(|(number, console)| (*number, console.panel.clone()))
            .collect();
        register_panel(cx, PANEL_NAME, move |context, _, _| {
            #[expect(
                clippy::expect_used,
                reason = "`collect_numbers` rejected a layout with a console that has no number"
            )]
            let number = number_of(context.info()).expect("a console has a number");
            panel_handle(panels[&number].clone())
        });
        self.dock_area
            .update(cx, |area, cx| area.load(layout, window, cx))?;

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

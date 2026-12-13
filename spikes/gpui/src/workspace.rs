use std::rc::Rc;

use gpui_kit::component::dock::{DockArea, DockLayout, DockSkin, panel_handle};
use gpui_kit::*;

use crate::backend::Backend;
use crate::bench::{self, Scenario};
use crate::console::ConsolePanel;
use crate::explorer::ExplorerPanel;
use crate::grid::GridPanel;

/// The window content: explorer on the left, console above the grid.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    pub explorer: Entity<ExplorerPanel>,
    pub console: Entity<ConsolePanel>,
    pub grid: Entity<GridPanel>,
}

impl Workspace {
    /// `backend` is `None` in synthetic mode.
    pub fn new(
        scenario: Option<Scenario>,
        backend: Option<Backend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("df-spike", Some(1), window, cx);
        let grid = cx.new(|cx| GridPanel::new(backend.clone(), window, cx));
        let explorer = cx.new(|cx| match backend.clone() {
            Some(backend) => ExplorerPanel::live(backend, grid.clone(), cx),
            None => ExplorerPanel::synthetic(cx),
        });
        let live = backend.map(|backend| (backend, grid.clone()));
        let console = cx.new(|cx| ConsolePanel::new(live, window, cx));

        let layout = DockLayout::h_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(explorer.clone()), cx),
                Some(px(320.)),
            )
            .child(
                DockLayout::v_split()
                    .child(
                        DockLayout::tabs().panel_view(panel_handle(console.clone()), cx),
                        Some(px(300.)),
                    )
                    .child(
                        DockLayout::tabs().panel_view(panel_handle(grid.clone()), cx),
                        None,
                    ),
                None,
            );
        dock_area.update(cx, |area, cx| area.set_center(layout, window, cx));

        if let Some(scenario) = scenario {
            cx.spawn_in(window, async move |this, cx| {
                bench::run(scenario, this, cx).await
            })
            .detach();
        }

        Self {
            dock_area,
            _dock_skin: dock_skin,
            explorer,
            console,
            grid,
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.dock_area.clone())
    }
}

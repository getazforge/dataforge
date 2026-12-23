use std::rc::Rc;

use gpui_kit::component::dock::{DockArea, DockLayout, DockSkin, panel_handle};
use gpui_kit::*;

use crate::backend::Backend;
use crate::console::ConsolePanel;
use crate::explorer::ExplorerPanel;
use crate::grid::GridPanel;

/// The window content: explorer on the left, console above the grid.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    #[cfg(test)]
    grid: Entity<GridPanel>,
}

impl Workspace {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("df-app", Some(1), window, cx);
        let grid = cx.new(|cx| GridPanel::new(backend.clone(), window, cx));
        let explorer = cx.new(|cx| ExplorerPanel::new(backend.clone(), grid.clone(), cx));
        let console = cx.new(|cx| ConsolePanel::new(backend, grid.clone(), window, cx));

        let layout = DockLayout::h_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(explorer), cx),
                Some(px(320.)),
            )
            .child(
                DockLayout::v_split()
                    .child(
                        DockLayout::tabs().panel_view(panel_handle(console), cx),
                        Some(px(300.)),
                    )
                    .child(
                        DockLayout::tabs().panel_view(panel_handle(grid.clone()), cx),
                        None,
                    ),
                None,
            );
        dock_area.update(cx, |area, cx| area.set_center(layout, window, cx));

        Self {
            dock_area,
            _dock_skin: dock_skin,
            #[cfg(test)]
            grid,
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.dock_area.clone())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, TestAppContext};

    use super::Workspace;
    use crate::backend::Backend;

    #[gpui_kit::test]
    fn run_shows_the_backends_error_above_the_grid(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Workspace::new(Backend::disconnected(), window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        let workspace = workspace.expect("the window builds its view");
        let grid = workspace.read_with(cx, |workspace, _| workspace.grid.clone());
        cx.run_until_parked();
        assert_eq!(grid.read_with(cx, |grid, cx| grid.error(cx)), None);

        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("run", cx);
        });
        cx.run_until_parked();

        assert_eq!(
            grid.read_with(cx, |grid, cx| grid.error(cx)).as_deref(),
            Some("the core thread has stopped")
        );
    }
}

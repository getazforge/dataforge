use std::rc::Rc;

use gpui_kit::component::dock::{
    DockArea, DockAreaState, DockLayout, DockPlacement, DockSkin, Panel, panel_handle,
    register_panel,
};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::backend::Backend;
use crate::console::ConsolePanel;
use crate::dev_source;
use crate::explorer::ExplorerPanel;
use crate::grid::GridPanel;
use crate::status_bar::StatusLine;
use crate::toolbar::toolbar;

const EXPLORER_WIDTH: Pixels = px(320.);
const OUTPUT_HEIGHT: Pixels = px(400.);

/// The window content: a toolbar, the explorer dock on the left, the console in the
/// editor area, the output dock below it and a status bar.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    explorer: Entity<ExplorerPanel>,
    console: Entity<ConsolePanel>,
    grid: Entity<GridPanel>,
    status_line: Entity<StatusLine>,
    _observe_docks: Subscription,
}

impl Workspace {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("df-app", Some(1), window, cx);
        // The toolbar is the one way to open and close a dock.
        dock_skin.set_toggle_button_visible(false, cx);
        dock_skin.set_collapsed_tab_bar_visible(false, cx);
        let grid = cx.new(|cx| GridPanel::new(backend.clone(), window, cx));
        let explorer = cx.new(|cx| ExplorerPanel::new(backend.clone(), grid.clone(), cx));
        let console = cx.new(|cx| ConsolePanel::new(backend, grid.clone(), window, cx));

        dock_area.update(cx, |area, cx| {
            let editors = DockLayout::tabs().panel_view(panel_handle(console.clone()), cx);
            area.set_center(editors, window, cx);
            let left = DockLayout::tabs().panel_view(panel_handle(explorer.clone()), cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock_size(DockPlacement::Left, EXPLORER_WIDTH, window, cx);
            let bottom = DockLayout::tabs().panel_view(panel_handle(grid.clone()), cx);
            area.set_dock(DockPlacement::Bottom, bottom, window, cx);
            area.set_dock_size(DockPlacement::Bottom, OUTPUT_HEIGHT, window, cx);
            // Panels stay in their docks, where the toolbar expects them; sizes still change.
            area.set_locked(true, window, cx);
        });

        let editor = console.read(cx).editor().clone();
        let data_source = dev_source::profile().config.name;
        let status_line = cx.new(|cx| StatusLine::new(data_source, editor, cx));
        // The toolbar shows which docks are open.
        let observe_docks = cx.observe(&dock_area, |_, _, cx| cx.notify());

        Self {
            dock_area,
            _dock_skin: dock_skin,
            explorer,
            console,
            grid,
            status_line,
            _observe_docks: observe_docks,
        }
    }

    /// The dock sizes and which docks are open.
    // Nothing writes it to disk yet: where the app's local store lives is undecided.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn layout(&self, cx: &App) -> DockAreaState {
        self.dock_area.read(cx).dump(cx)
    }

    /// Applies a layout taken with [`Self::layout`], keeping the live panels.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn restore(
        &mut self,
        layout: DockAreaState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        // The dock area rebuilds panels by name from a registry shared by the whole
        // app, so this window's panels are registered right before the load.
        register(&self.explorer, cx);
        register(&self.console, cx);
        register(&self.grid, cx);
        self.dock_area
            .update(cx, |area, cx| area.load(layout, window, cx))
    }
}

#[cfg_attr(not(test), expect(dead_code))]
fn register<P: Panel>(panel: &Entity<P>, cx: &mut App) {
    let name = panel.read(cx).panel_name();
    let panel = panel.clone();
    register_panel(cx, name, move |_, _, _| panel_handle(panel.clone()));
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(toolbar(&self.dock_area, cx))
            .child(div().flex_1().min_h_0().child(self.dock_area.clone()))
            .child(self.status_line.clone())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::component::dock::DockPlacement;
    use gpui_kit::component::input::Position;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px};

    use super::{EXPLORER_WIDTH, OUTPUT_HEIGHT, Workspace};
    use crate::backend::Backend;

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Workspace::new(Backend::disconnected(), window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        (workspace.expect("the window builds its view"), cx)
    }

    /// Which of the explorer, the editor area and the output dock are drawn.
    fn shown(cx: &mut VisualTestContext) -> [bool; 3] {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            ["explorer", "run", "output"].map(|id| window.try_find(id).is_some())
        })
    }

    fn click(id: &'static str, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
    }

    fn docks(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> [(Option<gpui_kit::Pixels>, bool); 2] {
        workspace.read_with(cx, |workspace, cx| {
            let area = workspace.dock_area.read(cx);
            [DockPlacement::Left, DockPlacement::Bottom]
                .map(|dock| (area.dock_size(dock), area.is_dock_open(dock)))
        })
    }

    #[gpui_kit::test]
    fn opens_with_the_explorer_the_editor_area_and_the_output_dock(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);

        assert_eq!(shown(cx), [true, true, true]);
        assert_eq!(
            docks(&workspace, cx),
            [(Some(EXPLORER_WIDTH), true), (Some(OUTPUT_HEIGHT), true)]
        );
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.find("status-bar").visible());
        });
    }

    #[gpui_kit::test]
    fn each_toggle_hides_and_shows_its_dock(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);

        click("toggle-explorer", cx);
        assert_eq!(shown(cx), [false, true, true]);
        click("toggle-output", cx);
        assert_eq!(shown(cx), [false, true, false]);
        click("toggle-explorer", cx);
        assert_eq!(shown(cx), [true, true, false]);
        click("toggle-output", cx);
        assert_eq!(shown(cx), [true, true, true]);
    }

    #[gpui_kit::test]
    fn a_fresh_window_restores_the_captured_layout(cx: &mut TestAppContext) {
        let (first, cx) = open(cx);
        cx.update(|window, cx| {
            let area = first.read(cx).dock_area.clone();
            area.update(cx, |area, cx| {
                area.set_dock_size(DockPlacement::Left, px(250.), window, cx);
                area.set_dock_size(DockPlacement::Bottom, px(220.), window, cx);
            });
        });
        click("toggle-output", cx);
        let layout = first.read_with(cx, |workspace, cx| workspace.layout(cx));

        let (second, cx) = open(cx);
        cx.update(|window, cx| {
            second
                .update(cx, |workspace, cx| workspace.restore(layout, window, cx))
                .expect("the layout loads");
        });

        assert_eq!(shown(cx), [true, true, false]);
        assert_eq!(
            docks(&second, cx),
            [(Some(px(250.)), true), (Some(px(220.)), false)]
        );
        // The restored dock still holds this window's live grid.
        click("toggle-output", cx);
        assert_eq!(shown(cx), [true, true, true]);
        click("run", cx);
        cx.run_until_parked();
        let grid = second.read_with(cx, |workspace, _| workspace.grid.clone());
        assert!(grid.read_with(cx, |grid, cx| grid.error(cx)).is_some());
    }

    #[gpui_kit::test]
    fn the_status_bar_follows_the_consoles_caret(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let (status_line, editor) = workspace.read_with(cx, |workspace, cx| {
            let editor = workspace.console.read(cx).editor().clone();
            (workspace.status_line.clone(), editor)
        });
        assert_eq!(status_line.read_with(cx, |line, cx| line.caret(cx)), "1:1");

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(Position::new(1, 4), window, cx);
            });
        });
        cx.run_until_parked();

        assert_eq!(status_line.read_with(cx, |line, cx| line.caret(cx)), "2:5");
    }

    #[gpui_kit::test]
    fn run_shows_the_backends_error_above_the_grid(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let grid = workspace.read_with(cx, |workspace, _| workspace.grid.clone());
        assert_eq!(grid.read_with(cx, |grid, cx| grid.error(cx)), None);

        click("run", cx);
        cx.run_until_parked();

        assert_eq!(
            grid.read_with(cx, |grid, cx| grid.error(cx)).as_deref(),
            Some("the core thread has stopped")
        );
    }
}

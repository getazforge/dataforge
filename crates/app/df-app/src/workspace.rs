use std::rc::Rc;

use gpui_kit::component::dock::{
    DockArea, DockAreaState, DockLayout, DockPlacement, DockSkin, Panel, panel_handle,
    register_panel,
};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::backend::Backend;
use crate::console::Script;
use crate::dev_source;
use crate::editor_area::EditorArea;
use crate::explorer::{DdlAnswered, ExplorerPanel, NewQueryRequested};
use crate::output::OutputPanel;
use crate::palette::{self, OpenCommands, OpenObjects, PaletteHost};
use crate::status_bar::StatusLine;
use crate::toolbar::toolbar;

const EXPLORER_WIDTH: Pixels = px(320.);
const OUTPUT_HEIGHT: Pixels = px(400.);

/// The window content: a toolbar, the explorer dock on the left, the consoles in the
/// editor area, the output dock below it and a status bar.
pub struct Workspace {
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    explorer: Entity<ExplorerPanel>,
    editors: Entity<EditorArea>,
    output: Entity<OutputPanel>,
    status_line: Entity<StatusLine>,
    palette: Entity<PaletteHost>,
    /// Holds the focus when nothing else does, so that the shortcuts still arrive.
    focus_handle: FocusHandle,
    _focus_lost: Subscription,
    _observe_toolbar_state: [Subscription; 2],
    _new_query: Subscription,
    _ddl: Subscription,
}

impl Workspace {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("df-app", Some(1), window, cx);
        // The toolbar is the one way to open and close a dock.
        dock_skin.set_toggle_button_visible(false, cx);
        dock_skin.set_collapsed_tab_bar_visible(false, cx);
        let output = cx.new(|cx| OutputPanel::new(backend.clone(), window, cx));
        let data_source = dev_source::profile().config;
        let explorer = cx
            .new(|cx| ExplorerPanel::new(backend.clone(), data_source.engine, output.clone(), cx));

        dock_area.update(cx, |area, cx| {
            let left = DockLayout::tabs().panel_view(panel_handle(explorer.clone()), cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock_size(DockPlacement::Left, EXPLORER_WIDTH, window, cx);
            let bottom = DockLayout::tabs().panel_view(panel_handle(output.clone()), cx);
            area.set_dock(DockPlacement::Bottom, bottom, window, cx);
            area.set_dock_size(DockPlacement::Bottom, OUTPUT_HEIGHT, window, cx);
            // Panels stay in their docks, where the toolbar expects them; sizes still change.
            // The lock covers the whole area, so the editor area moves and closes consoles
            // from actions of its own.
            area.set_locked(true, window, cx);
        });

        let editors =
            cx.new(|cx| EditorArea::new(dock_area.clone(), backend, output.clone(), window, cx));
        let status_line = cx.new(|cx| StatusLine::new(data_source.name, editors.clone(), cx));
        let new_query = cx.subscribe_in(
            &explorer,
            window,
            |this, _, _: &NewQueryRequested, window, cx| {
                this.editors
                    .update(cx, |editors, cx| editors.open_console(window, cx));
            },
        );
        let ddl = cx.subscribe_in(&explorer, window, Self::show_ddl);
        // The toolbar shows which docks are open and whether the console can be split off.
        let observe_toolbar_state = [
            cx.observe(&dock_area, |_, _, cx| cx.notify()),
            cx.observe(&editors, |_, _, cx| cx.notify()),
        ];

        palette::bind_keys(cx);
        let palette =
            cx.new(|_| PaletteHost::new(dock_area.clone(), explorer.clone(), editors.clone()));

        let focus_lost = cx.on_focus_lost(window, Self::keep_focus);

        Self {
            palette,
            focus_handle: cx.focus_handle(),
            _focus_lost: focus_lost,
            dock_area,
            _dock_skin: dock_skin,
            explorer,
            editors,
            output,
            status_line,
            _observe_toolbar_state: observe_toolbar_state,
            _new_query: new_query,
            _ddl: ddl,
        }
    }

    /// Opens a generated script in a new console, or logs why there is none.
    fn show_ddl(
        &mut self,
        _: &Entity<ExplorerPanel>,
        answer: &DdlAnswered,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editors.update(cx, |editors, cx| match &answer.script {
            Ok(text) => {
                let script = Script {
                    title: format!("{}.sql", answer.name).into(),
                    text: text.clone(),
                };
                editors.open_script(script, window, cx);
            }
            Err(error) => {
                let what = format!("Generate DDL {}", answer.qualified_name);
                editors.log_failure(what, error.clone(), window, cx);
            }
        });
    }

    /// Takes the focus when the element that had it leaves the window, as a panel of
    /// a closed dock does, so that the shortcuts still arrive. A closing dialog is not
    /// inside the workspace, and gives its focus back by itself.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = window
            .focus_lost_restore_target(cx)
            .is_some_and(|target| self.focus_handle.contains(&target, window));
        if inside {
            window.focus(&self.focus_handle, cx);
            // GPUI does not redraw for focus moved by a focus-lost listener.
            window.defer(cx, |window, _| window.refresh());
        }
    }

    #[cfg(test)]
    pub fn dock_area(&self) -> &Entity<DockArea> {
        &self.dock_area
    }

    #[cfg(test)]
    pub fn editors(&self) -> &Entity<EditorArea> {
        &self.editors
    }

    #[cfg(test)]
    pub fn explorer(&self) -> &Entity<ExplorerPanel> {
        &self.explorer
    }

    #[cfg(test)]
    pub fn output(&self) -> &Entity<OutputPanel> {
        &self.output
    }

    #[cfg(test)]
    pub fn status_line(&self) -> &Entity<StatusLine> {
        &self.status_line
    }

    /// The dock sizes, which docks are open, and the editor area's tabs and splits.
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
        register(&self.output, cx);
        self.editors
            .update(cx, |editors, cx| editors.restore(layout, window, cx))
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
            .key_context(palette::CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &OpenCommands, window, cx| {
                this.palette
                    .update(cx, |palette, cx| palette.open("", window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenObjects, window, cx| {
                this.palette
                    .update(cx, |palette, cx| palette.open("@", window, cx));
            }))
            .child(toolbar(&self.dock_area, &self.editors, cx))
            .child(div().flex_1().min_h_0().child(self.dock_area.clone()))
            .child(self.status_line.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use gpui_kit::component::Root;
    use gpui_kit::component::dock::DockPlacement;
    use gpui_kit::component::input::Position;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px};

    use super::{EXPLORER_WIDTH, OUTPUT_HEIGHT, Workspace};
    use crate::backend::Backend;

    pub(crate) fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        open_with(Backend::disconnected(), cx)
    }

    pub(crate) fn open_with(
        backend: Backend,
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Workspace::new(backend, window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        // Focus listeners only run in the active window.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (workspace.expect("the window builds its view"), cx)
    }

    /// Which of the explorer, the editor area and the output dock are drawn.
    pub(crate) fn shown(cx: &mut VisualTestContext) -> [bool; 3] {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            ["explorer", "run", "output"].map(|id| window.try_find(id).is_some())
        })
    }

    pub(crate) fn click(id: &'static str, cx: &mut VisualTestContext) {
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
        // The restored dock still holds this window's live output panel.
        click("run", cx);
        assert_eq!(shown(cx), [true, true, true]);
        assert_eq!(logged(&second, cx).len(), 1);
    }

    #[gpui_kit::test]
    fn the_status_bar_follows_the_consoles_caret(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        let (status_line, editor) = workspace.read_with(cx, |workspace, cx| {
            let console = workspace.editors.read(cx).active_console();
            let editor = console
                .expect("a console is open")
                .read(cx)
                .editor()
                .clone();
            (workspace.status_line.clone(), editor)
        });
        let caret =
            |cx: &mut VisualTestContext| status_line.read_with(cx, |line, cx| line.caret(cx));
        assert_eq!(caret(cx).as_deref(), Some("1:1"));

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(Position::new(1, 4), window, cx);
            });
        });
        cx.run_until_parked();

        assert_eq!(caret(cx).as_deref(), Some("2:5"));
    }

    /// What the output dock's console logged, as each entry's outcome.
    fn logged(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, cx| {
            let output = workspace
                .output
                .read(cx)
                .console()
                .expect("a console shows");
            let entries = output.read(cx).log().entries();
            entries
                .iter()
                .map(|entry| format!("{:?}", entry.outcome))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn run_logs_the_backends_error(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx);
        assert!(logged(&workspace, cx).is_empty());

        click("run", cx);

        assert_eq!(
            logged(&workspace, cx),
            [r#"Failed("the core thread has stopped")"#]
        );
    }
}

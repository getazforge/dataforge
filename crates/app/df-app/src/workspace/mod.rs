#[cfg(test)]
pub(crate) mod event_tests;
mod events;
mod welcome;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use df_core::workspace::{QueryFileStore, QueryHistory, WorkspaceStore};
use forge_secrets::SecretStore;
use gpui_kit::component::dock::{
    DockArea, DockAreaState, DockLayout, DockPlacement, DockSkin, Panel, panel_handle,
    register_panel,
};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::{Backend, NO_SOURCE};
use crate::console::Script;
use crate::editor_area::EditorArea;
use crate::explorer::{
    self, AddDataSourceRequested, DdlAnswered, EditTable, ExplorerPanel, NewQueryRequested,
};
use crate::files::{self, FilesPanel};
use crate::layouts::Layouts;
use crate::output::OutputPanel;
use crate::palette::{
    self, CloseProjectRequested, OpenCommands, OpenObjects, OpenSettings, PaletteHost, Quit,
    QuitRequested,
};
use crate::production;
use crate::project_store;
use crate::query_history;
use crate::saved_tabs::{self, Saving};
use crate::source_label;
use crate::start_window;
use crate::status_bar::StatusLine;
use crate::stripe::{right_stripe, stripe};
use crate::theme;
use crate::title_bar::title_bar;

const EXPLORER_WIDTH: Pixels = px(320.);
const OUTPUT_HEIGHT: Pixels = px(400.);

/// What the app is started with, and every project is opened with.
#[derive(Clone)]
pub struct Setup {
    pub backend: Backend,
    /// Without it no tabs or dock layout are restored or saved, there are no named
    /// layouts nor query files, the data sources are read-only, and the project cannot be
    /// closed.
    pub config_dir: Option<PathBuf>,
    /// Where the data sources' passwords are kept.
    pub secrets: Arc<dyn SecretStore>,
}

/// The window content: a title bar with the main menu and the toolbar, the explorer dock on
/// the left, the consoles in the editor area, the output dock below it, the files dock on
/// the right and a status bar.
pub struct Workspace {
    project: SharedString,
    dock_area: Entity<DockArea>,
    _dock_skin: Rc<DockSkin>,
    explorer: Entity<ExplorerPanel>,
    editors: Entity<EditorArea>,
    output: Entity<OutputPanel>,
    files: Option<Entity<FilesPanel>>,
    status_line: Entity<StatusLine>,
    palette: Entity<PaletteHost>,
    /// Holds the focus when nothing else does, so that the shortcuts still arrive.
    focus_handle: FocusHandle,
    _focus_lost: Subscription,
    _window_activation: Subscription,
    _observe_toolbar_state: [Subscription; 2],
    _new_query: Subscription,
    _add_data_source: Subscription,
    _ddl: Subscription,
    _close_project: Subscription,
    _quit: Subscription,
    _events: events::Events,
    saving: Option<Saving>,
    /// What the project was opened with, to open the next one with.
    setup: Setup,
}

impl Workspace {
    /// Opens `project`.
    pub fn new(setup: Setup, project: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Setup {
            backend,
            config_dir,
            secrets,
        } = setup.clone();
        project_store::open(config_dir.clone(), &project, cx);
        let (dock_area, dock_skin) = DockSkin::dock_area("df-app", Some(1), window, cx);
        // The toolbar is the one way to open and close a dock.
        dock_skin.set_toggle_button_visible(false, cx);
        dock_skin.set_collapsed_tab_bar_visible(false, cx);
        let output = cx.new(|cx| OutputPanel::new(backend.clone(), window, cx));
        let explorer = cx.new(|cx| {
            ExplorerPanel::new(
                backend.clone(),
                backend.engine(),
                output.clone(),
                window,
                cx,
            )
        });
        if config_dir.is_some() && nothing_saved(&backend) {
            explorer.update(cx, |explorer, cx| explorer.offer_engines(cx));
        }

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

        let history = cx.new(|_| QueryHistory::default());
        let store = config_dir
            .as_deref()
            .map(|directory| QueryFileStore::new(directory, &project));
        let editors = cx.new(|_| {
            EditorArea::new(
                dock_area.clone(),
                backend.clone(),
                output.clone(),
                explorer.clone(),
                config_dir.clone(),
                secrets,
                history,
            )
            .with_files(store.clone())
        });
        let files = store
            .map(|store| files::add_dock(store, backend.clone(), &editors, &dock_area, window, cx));
        let saving = saved_tabs::restore(
            config_dir.clone(),
            project.clone(),
            &dock_area,
            &editors,
            window,
            cx,
        );
        let status_line = cx.new(|cx| {
            let output = output.clone();
            StatusLine::new(
                backend.clone(),
                explorer.clone(),
                editors.clone(),
                output,
                cx,
            )
        });
        let new_query = cx.subscribe_in(
            &explorer,
            window,
            |this, _, _: &NewQueryRequested, window, cx| {
                this.editors
                    .update(cx, |editors, cx| editors.open_console(window, cx));
            },
        );
        let add_data_source = cx.subscribe_in(
            &explorer,
            window,
            |this, _, request: &AddDataSourceRequested, window, cx| {
                this.editors.update(cx, |editors, cx| {
                    editors.add_data_source(request.0, window, cx)
                });
            },
        );
        let ddl = cx.subscribe_in(&explorer, window, Self::show_ddl);
        // The toolbar shows which docks are open and whether the console can be split off.
        let observe_toolbar_state = [
            cx.observe(&dock_area, |_, _, cx| cx.notify()),
            cx.observe(&editors, |_, _, cx| cx.notify()),
        ];

        palette::bind_keys(cx);
        explorer::bind_keys(cx);
        query_history::bind_keys(cx);
        let layouts = cx.new(|_| Layouts::new(config_dir, dock_area.clone(), editors.clone()));
        let palette = cx.new(|_| {
            PaletteHost::new(
                explorer.clone(),
                editors.clone(),
                layouts,
                files.clone(),
                setup.config_dir.is_some(),
            )
        });
        let close_project = cx.subscribe_in(&palette, window, Self::close_project);
        let quit = cx.subscribe_in(
            &palette,
            window,
            |this, _, _: &QuitRequested, window, cx| {
                this.quit(window, cx);
            },
        );

        let events = events::watch(&setup, &explorer, &editors, window, cx);

        window.set_window_title(&project);
        let focus_lost = cx.on_focus_lost(window, Self::keep_focus);
        let window_activation = cx.observe_window_activation(window, |_, window, cx| {
            theme::blink_caret(window.is_window_active(), cx);
        });

        Self {
            project: project.into(),
            palette,
            focus_handle: cx.focus_handle(),
            _focus_lost: focus_lost,
            _window_activation: window_activation,
            dock_area,
            _dock_skin: dock_skin,
            explorer,
            editors,
            output,
            files,
            status_line,
            _observe_toolbar_state: observe_toolbar_state,
            _new_query: new_query,
            _add_data_source: add_data_source,
            _ddl: ddl,
            _close_project: close_project,
            _quit: quit,
            _events: events,
            saving,
            setup,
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
                    title: Some(format!("{}.sql", answer.name).into()),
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

    /// Leaves the project for the start window, asking first about what would be
    /// lost, as closing the window does.
    fn close_project(
        &mut self,
        _: &Entity<PaletteHost>,
        _: &CloseProjectRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            workspace.update(cx, |workspace, cx| workspace.leave(window, cx));
        };
        let may_leave = self.editors.update(cx, |editors, cx| {
            editors.may_close_window(leave, window, cx)
        });
        if may_leave {
            self.leave(window, cx);
        }
    }

    /// Closes the window as its own button does, and the app with it: macOS would keep it
    /// running without one.
    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            workspace.update(cx, |workspace, cx| workspace.save_and_quit(window, cx));
        };
        let may_quit = self.editors.update(cx, |editors, cx| {
            editors.may_close_window(leave, window, cx)
        });
        if may_quit {
            self.save_and_quit(window, cx);
        }
    }

    fn save_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        window.remove_window();
        cx.quit();
    }

    /// Saves the project, ends its sessions and replaces the window's content.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config_dir) = &self.setup.config_dir else {
            return;
        };
        let store = WorkspaceStore::new(config_dir);
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        self.editors.read(cx).end_sessions();
        start_window::follow_close(self.setup.clone(), &store, window, cx);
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
    // Only the dock sizes and open state are saved so far, by `saved_tabs`.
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
        if let Some(files) = &self.files {
            register(files, cx);
        }
        self.editors
            .update(cx, |editors, cx| editors.restore(layout, window, cx))
    }
}

/// Whether the app has no data source because none is saved, and not because the saved
/// ones cannot be read.
fn nothing_saved(backend: &Backend) -> bool {
    backend.source().err() == Some(NO_SOURCE)
}

#[cfg_attr(not(test), expect(dead_code))]
fn register<P: Panel>(panel: &Entity<P>, cx: &mut App) {
    let name = panel.read(cx).panel_name();
    let panel = panel.clone();
    register_panel(cx, name, move |_, _, _| panel_handle(panel.clone()));
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Every part of the window says that a mistake here is expensive.
        let source = self.setup.backend.source_name();
        let frame = production::is_production(&source, cx)
            .then(|| source_label::color_of(&source, cx).unwrap_or(cx.theme().danger));
        v_flex()
            .size_full()
            .when_some(frame, |this, color| this.border_2().border_color(color))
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
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.editors
                    .update(cx, |editors, cx| editors.open_settings(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .on_action(cx.listener(|this, _: &EditTable, window, cx| {
                this.explorer
                    .update(cx, |explorer, cx| explorer.edit_selected(window, cx));
            }))
            .child(title_bar(
                &self.project,
                &self.palette,
                &self.dock_area,
                &self.editors,
                self.saving.as_ref().map(Saving::may_close),
                window,
                cx,
            ))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(stripe(&self.dock_area, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .child(self.dock_area.clone())
                            .children(self.welcome(cx)),
                    )
                    .children(right_stripe(&self.dock_area, cx)),
            )
            .child(self.status_line.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests;

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use df_core::commands::{self, Command};
use forge_secrets::MemoryStore;
use gpui_kit::component::Root;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::component::input::{EditorState, Position};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, AppContext, Entity, TestAppContext, VisualTestContext, px};

use super::{EXPLORER_WIDTH, OUTPUT_HEIGHT, Setup, Workspace};
use crate::backend::{Backend, BrowseCommand, Sources};
use crate::explorer::tests::{browse, label};
use crate::grid::Takes;
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::theme;

/// A configuration folder of the test's own, that removes itself.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    pub(crate) fn new(test: &str) -> Self {
        // Tests run at once in one process, and two may give the same name.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("df-app-{}-{number}-{test}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&directory);
        Self(directory)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_with(Backend::disconnected(), cx)
}

/// The statements [`open_with`] gives the first console to run.
pub(crate) const SCRIPT: &str = "select 1;\nselect 2;\n";

pub(crate) fn open_with(
    sources: impl Into<Sources>,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, cx) = open_in(sources, None, cx);
    write(&workspace, SCRIPT, cx);
    (workspace, cx)
}

fn active_editor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<EditorState> {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors.read(cx).active_console();
        console
            .expect("a console is open")
            .read(cx)
            .editor()
            .clone()
    })
}

/// Replaces the active console's text, leaving the caret at its start.
pub(crate) fn write(workspace: &Entity<Workspace>, text: &str, cx: &mut VisualTestContext) {
    let editor = active_editor(workspace, cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_value(text.to_owned(), window, cx);
            editor.set_cursor_position(Position::default(), window, cx);
        });
    });
    cx.run_until_parked();
}

pub(crate) fn open_in(
    sources: impl Into<Sources>,
    config_dir: Option<PathBuf>,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_set(sources, config_dir, |_| {}, cx)
}

/// [`open_in`], once `change` has set the app up.
pub(crate) fn open_set(
    sources: impl Into<Sources>,
    config_dir: Option<PathBuf>,
    change: impl FnOnce(&mut App),
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(config_dir.as_deref(), cx);
        change(cx);
    });
    let mut sources = sources.into();
    if let Some(folder) = &config_dir {
        sources.set_store(folder, Arc::new(MemoryStore::default()));
    }
    let mut workspace = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let setup = Setup {
            sources: cx.new(|_| sources),
            config_dir,
        };
        let view = cx.new(|cx| Workspace::new(setup, DEFAULT_PROJECT.to_owned(), window, cx));
        workspace = Some(view.clone());
        Root::new(view, window, cx)
    });
    // Focus listeners only run in the active window.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (workspace.expect("the window builds its view"), cx)
}

/// The titles of the commands the palette and the main menu would enable now.
pub(crate) fn enabled_commands(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<&'static str> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let grid = Takes::of(window.focused(cx).as_ref(), window, cx);
        let palette = workspace.read(cx).palette.read(cx);
        commands::commands()
            .iter()
            .filter(|command| palette.can_run(command, grid, cx))
            .map(Command::title)
            .collect()
    })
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

    click("stripe-explorer", cx);
    assert_eq!(shown(cx), [false, true, true]);
    click("stripe-output", cx);
    assert_eq!(shown(cx), [false, true, false]);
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
    let caret = |cx: &mut VisualTestContext| status_line.read_with(cx, |line, cx| line.caret(cx));
    assert_eq!(caret(cx).as_deref(), Some("1:1"));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(1, 4), window, cx);
        });
    });
    cx.run_until_parked();

    assert_eq!(caret(cx).as_deref(), Some("2:5"));
}

#[gpui_kit::test]
fn the_status_bar_names_the_line_separator_and_the_connection(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_with(backend, cx);
    let line = workspace.read_with(cx, |workspace, _| workspace.status_line.clone());
    let separator =
        |cx: &mut VisualTestContext| line.read_with(cx, |line, cx| line.line_separator(cx));
    assert_eq!(separator(cx), Some("LF"));
    write(&workspace, "select 1;\r\nselect 2;", cx);
    assert_eq!(separator(cx), Some("CRLF"));

    assert_eq!(label("connection", cx).as_deref(), Some("Connecting"));
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    reply.send(Ok(Vec::new())).expect("the panel waits");
    assert_eq!(label("connection", cx).as_deref(), Some("Connected"));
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

#[gpui_kit::test]
fn without_a_data_source_run_is_refused_in_the_output(cx: &mut TestAppContext) {
    let (workspace, cx) = open_with(Sources::unserved(None), cx);

    assert_eq!(shown(cx), [true, true, true]);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("unavailable").visible());
    });
    let status_line = workspace.read_with(cx, |workspace, _| workspace.status_line.clone());
    assert!(status_line.read_with(cx, |line, cx| line.data_source(cx).is_none()));

    click("run", cx);

    assert_eq!(logged(&workspace, cx), [r#"Failed("No data sources")"#]);
}

#[gpui_kit::test]
fn an_idle_or_inactive_window_draws_no_caret_blinks(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let editor = active_editor(&workspace, cx);
    let blinks = Rc::new(Cell::new(0));
    let count = Rc::clone(&blinks);
    let _observed = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        cx.observe(&editor, move |_, _| count.set(count.get() + 1))
    });
    cx.run_until_parked();
    let blinks_in = |seconds, cx: &mut VisualTestContext| {
        blinks.set(0);
        for _ in 0..seconds * 4 {
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        }
        blinks.get()
    };

    assert!(blinks_in(5, cx) > 0, "the caret of a console in use blinks");
    blinks_in(6, cx);
    assert_eq!(blinks_in(5, cx), 0, "idle");

    cx.deactivate_window();
    assert_eq!(blinks_in(5, cx), 0, "inactive");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(blinks_in(5, cx) > 0, "active again");

    cx.deactivate_window();
    assert_eq!(blinks_in(5, cx), 0, "inactive before it was idle");
}

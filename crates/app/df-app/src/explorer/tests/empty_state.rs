//! The engine tiles shown while nothing is saved.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use df_core::connection::{BundledDriver, search_engines};
use df_driver_api::Engine;
use forge_secrets::MemoryStore;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use crate::backend::{ActiveSource, Backend};
use crate::data_sources::tests::{click, label, listed, name_is_focused};
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in};

/// The app as `main` starts it on a `config_dir` it gets no data source from. With one,
/// `main` also starts the core, whose late answers would outlive the test.
fn open(
    config_dir: Option<PathBuf>,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let secrets = Arc::new(MemoryStore::default());
    let source = ActiveSource::first_saved(config_dir.as_deref(), secrets);
    let backend = Backend::start(source).expect("the core starts");
    open_in(backend, config_dir, cx)
}

fn focused(id: (&'static str, usize), cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).focused() == Some(true)
    })
}

/// The accessible names of the tiles.
fn tiles(cx: &mut VisualTestContext) -> Vec<String> {
    (0..)
        .map_while(|position: usize| label(("engine-tile", position), cx))
        .collect()
}

fn tile_of(engine: Engine) -> (&'static str, usize) {
    let position = search_engines("")
        .iter()
        .position(|driver| driver.engine == engine);
    ("engine-tile", position.expect("the engine is bundled"))
}

#[gpui_kit::test]
fn with_no_profiles_each_bundled_engine_has_a_tile(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-empty");
    let (_, cx) = open(Some(folder.0.clone()), cx);

    let engines: Vec<String> = search_engines("")
        .iter()
        .map(BundledDriver::display_name)
        .collect();
    assert_eq!(tiles(cx), engines);
    assert_eq!(label("unavailable", cx), None);
}

#[gpui_kit::test]
fn with_a_data_source_there_are_no_tiles(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-source");
    let (_, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);

    assert_eq!(tiles(cx), [""; 0]);
}

#[gpui_kit::test]
fn an_unreadable_profile_is_reported_without_tiles(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-damaged");
    fs::create_dir_all(folder.0.join("profiles")).expect("the folder is made");
    fs::write(folder.0.join("profiles/connection-a.json"), "{").expect("the file is written");
    let (_, cx) = open(Some(folder.0.clone()), cx);

    assert_eq!(tiles(cx), [""; 0]);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("unavailable").visible());
    });
}

#[gpui_kit::test]
fn without_a_config_folder_there_are_no_tiles(cx: &mut TestAppContext) {
    let (_, cx) = open(None, cx);

    assert_eq!(tiles(cx), [""; 0]);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("unavailable").visible());
    });
}

#[gpui_kit::test]
fn a_tile_adds_a_data_source_of_its_engine_and_asks_for_its_name(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-click");
    let (workspace, cx) = open(Some(folder.0.clone()), cx);

    click(tile_of(Engine::SqlServer), cx);

    assert_eq!(
        label("source-engine", cx),
        Some(Engine::SqlServer.to_string())
    );
    assert_eq!(listed(cx).len(), 1);
    assert!(name_is_focused(&workspace, cx));
}

#[gpui_kit::test]
fn a_tile_keeps_what_the_open_tab_has_unsaved(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-unsaved");
    let (workspace, cx) = open(Some(folder.0.clone()), cx);
    click(tile_of(Engine::Postgres), cx);
    cx.simulate_keystrokes("secondary-a");
    cx.update(|window, cx| window.input("warehouse", cx));
    // Out of sight, so that the second tile has to bring the tab back.
    click("new-console", cx);

    click(tile_of(Engine::MySql), cx);

    let names = listed(cx);
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"warehouse".to_owned()), "{names:?}");
    assert_eq!(label("source-engine", cx), Some(Engine::MySql.to_string()));
    assert!(name_is_focused(&workspace, cx));
}

#[gpui_kit::test]
fn tab_reaches_a_tile_and_enter_presses_it(cx: &mut TestAppContext) {
    let folder = Folder::new("tiles-keyboard");
    let (_, cx) = open(Some(folder.0.clone()), cx);

    // Out of the console, where Tab indents; then past the menu bar and the toolbar.
    cx.update(|window, cx| window.blur(cx));
    for _ in 0..40 {
        cx.simulate_keystrokes("tab");
        if focused(("engine-tile", 0), cx) {
            break;
        }
    }
    assert!(
        focused(("engine-tile", 0), cx),
        "Tab reaches the first tile"
    );
    cx.simulate_keystrokes("enter");
    // A button is pressed when the key comes up.
    let keystroke = Keystroke::parse("enter").expect("a keystroke");
    cx.simulate_event(KeyUpEvent { keystroke });

    assert_eq!(listed(cx).len(), 1);
}

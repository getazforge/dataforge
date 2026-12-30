//! The dock layout kept from one run to the next.

use df_core::workspace::{SavedDock, SavedLayout};
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::px;
use gpui_kit::test::TestWindowExt;

use super::*;
use crate::saved_tabs::docks;
use crate::workspace::tests::{open, shown};

/// The files dock as a first run leaves it.
const FILES: SavedDock = SavedDock {
    size: 280.,
    open: false,
};

fn saved_docks(left: (f32, bool), bottom: (f32, bool)) -> SavedLayout {
    let dock = |(size, open)| SavedDock { size, open };
    SavedLayout {
        left: dock(left),
        bottom: dock(bottom),
        right: Some(FILES),
    }
}

fn docks_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> SavedLayout {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        docks::read(workspace.dock_area().read(cx)).expect("both docks exist")
    })
}

fn resize(workspace: &Entity<Workspace>, left: f32, bottom: f32, cx: &mut VisualTestContext) {
    let area = workspace.read_with(cx, |workspace, _| workspace.dock_area().clone());
    cx.update(|window, cx| {
        area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Left, px(left), window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(bottom), window, cx);
        });
    });
}

#[gpui_kit::test]
fn dock_sizes_and_closed_docks_survive_closing_the_window(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-close");
    let (first, visual) = folder.open(cx);
    resize(&first, 250., 220., visual);
    click("toggle-output", visual);
    close_window(visual);

    let (second, cx) = folder.open(cx);

    assert_eq!(shown(cx), [true, true, false]);
    assert_eq!(
        docks_of(&second, cx),
        saved_docks((250., true), (220., false))
    );
    // A closed dock keeps the size it opens with.
    click("toggle-output", cx);
    assert_eq!(
        docks_of(&second, cx),
        saved_docks((250., true), (220., true))
    );
}

#[gpui_kit::test]
fn quitting_saves_the_docks(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-quit");
    let (workspace, visual) = folder.open(cx);
    resize(&workspace, 280., 300., visual);
    click("toggle-explorer", visual);
    visual.run_until_parked();

    cx.quit();

    assert_eq!(
        folder.store().load_docks(PROJECT).unwrap(),
        Some(saved_docks((280., false), (300., true)))
    );
}

#[gpui_kit::test]
fn a_first_run_and_a_file_without_docks_get_the_defaults(cx: &mut TestAppContext) {
    let (without_folder, visual) = open(cx);
    let defaults = docks_of(&without_folder, visual);
    // Query files need the folder.
    assert_eq!(defaults.right, None);
    let defaults = SavedLayout {
        right: Some(FILES),
        ..defaults
    };
    let folder = Folder::new("docks-first-run");

    let (first_run, visual) = folder.open(cx);
    assert_eq!(docks_of(&first_run, visual), defaults);

    let tabs = [tab("dfaudit-pg-a", "select 1", 1, 1)];
    fs::remove_file(folder.file()).ok();
    folder.store().save(PROJECT, &tabs).unwrap();
    let (old_file, visual) = folder.open(cx);
    assert_eq!(docks_of(&old_file, visual), defaults);
    assert_eq!(open_tabs(&old_file, visual), tabs);
}

#[gpui_kit::test]
fn a_dock_saved_larger_than_the_window_leaves_room_to_resize_it(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-large");
    let docks = saved_docks((3000., true), (3000., true));
    folder.file();
    folder.store().save_docks(PROJECT, docks).unwrap();

    let (workspace, cx) = folder.open(cx);

    let viewport = cx.update(|window, _| window.viewport_size());
    let restored = docks_of(&workspace, cx);
    assert_eq!(restored.left.size, f32::from(viewport.width) - 100.);
    assert_eq!(restored.bottom.size, f32::from(viewport.height) - 100.);
}

#[gpui_kit::test]
fn the_files_dock_comes_back_open_at_its_size(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-files");
    let (first, visual) = folder.open(cx);
    click("stripe-files", visual);
    let area = first.read_with(visual, |workspace, _| workspace.dock_area().clone());
    visual.update(|window, cx| {
        area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Right, px(210.), window, cx)
        });
    });
    close_window(visual);

    let (second, cx) = folder.open(cx);

    let right = Some(SavedDock {
        size: 210.,
        open: true,
    });
    assert_eq!(docks_of(&second, cx).right, right);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("files").visible());
    });
}

#[gpui_kit::test]
fn the_output_hides_behind_a_tab_without_any_and_comes_back(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-settings");
    let (_, visual) = folder.open(cx);
    for tab in ["open-settings", "open-data-sources"] {
        click(tab, visual);
        assert_eq!(shown(visual), [true, false, false], "{tab}");
    }
    click("new-console", visual);
    assert_eq!(shown(visual), [true, true, true]);

    // Closed by hand, it stays closed.
    click("open-data-sources", visual);
    click("close-data-sources", visual);
    click("toggle-output", visual);
    click("open-settings", visual);
    click("close-settings", visual);
    assert_eq!(shown(visual), [true, true, false]);
    click("toggle-output", visual);

    // Beside a console it is of use.
    click("split-right", visual);
    click("open-settings", visual);
    assert_eq!(shown(visual), [true, true, true]);
}

#[gpui_kit::test]
fn a_hidden_output_is_saved_as_it_comes_back(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-hidden");
    let (_, visual) = folder.open(cx);
    click("open-settings", visual);
    assert_eq!(shown(visual), [true, false, false]);
    close_window(visual);

    let (_, cx) = folder.open(cx);
    assert_eq!(shown(cx), [true, true, true]);
}

#[gpui_kit::test]
fn a_table_opened_beside_the_settings_shows(cx: &mut TestAppContext) {
    let folder = Folder::new("docks-table");
    let (workspace, cx) = folder.open(cx);
    click("open-settings", cx);
    assert_eq!(shown(cx), [true, false, false]);

    let output = workspace.read_with(cx, |workspace, _| workspace.output().clone());
    output.update(cx, |output, cx| {
        output.open_table(Backend::disconnected(), "public", "orders", cx);
    });
    assert_eq!(shown(cx), [true, false, true]);
}

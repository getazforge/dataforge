use df_core::keymap::Action;
use gpui_kit::component::dock::{PanelInfo, PanelState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

use crate::backend::{Backend, BrowseCommand, Command};
use crate::grid::tests::page;
use crate::palette::tests::{chord, keys};
use crate::workspace::tests::{Folder, click, open, open_in, open_with};

/// The open window with that title.
pub(crate) fn window_called(title: &str, cx: &mut TestAppContext) -> Option<VisualTestContext> {
    window_where(|shown| shown == title, cx)
}

/// The first open window whose title is `wanted`.
pub(crate) fn window_where(
    wanted: impl Fn(&str) -> bool,
    cx: &mut TestAppContext,
) -> Option<VisualTestContext> {
    cx.run_until_parked();
    let windows = cx.windows();
    let mut windows = windows
        .into_iter()
        .map(|window| VisualTestContext::from_window(window, cx));
    windows.find_map(|mut window| {
        let title = window.window_title()?;
        wanted(&title).then_some(window)
    })
}

fn open_settings(main: &mut VisualTestContext) -> VisualTestContext {
    click("open-settings", main);
    window_called("Settings", main).expect("the window is open")
}

#[gpui_kit::test]
fn a_window_opens_again_with_the_size_it_was_left_with(cx: &mut TestAppContext) {
    let folder = Folder::new("windows-place");
    let (_, main) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    let bounds = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds());

    let settings = &mut open_settings(main);
    let first = bounds(settings);
    assert_eq!(first.center(), bounds(main).center());
    settings.simulate_resize(size(px(700.), px(500.)));
    keys("escape", settings);
    assert!(window_called("Settings", main).is_none());

    let settings = &mut open_settings(main);
    assert_eq!(bounds(settings).origin, first.origin);
    assert_eq!(bounds(settings).size, size(px(700.), px(500.)));
}

#[gpui_kit::test]
fn the_main_window_takes_the_others_with_it(cx: &mut TestAppContext) {
    let folder = Folder::new("windows-main");
    let (_, main) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    let settings = open_settings(main);
    settings.simulate_resize(size(px(700.), px(500.)));

    assert!(main.simulate_close());

    assert!(window_called("Settings", main).is_none());
    let store = df_core::workspace::WorkspaceStore::new(&folder.0);
    let place = store.load_window("settings").expect("the file is read");
    assert_eq!(place.expect("the place is saved").width, 700.);
}

#[gpui_kit::test]
fn quitting_from_a_window_quits_the_app(cx: &mut TestAppContext) {
    let (_, main) = open(cx);
    let settings = &mut open_settings(main);

    keys(&chord(Action::Quit), settings);
    main.run_until_parked();

    assert!(main.windows().is_empty());
}

/// Whether the settings window shows the setting `key`.
fn shows_setting(key: &'static str, main: &mut VisualTestContext) -> bool {
    let mut settings = window_called("Settings", main).expect("the window is open");
    settings.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(key).is_some()
    })
}

#[gpui_kit::test]
fn the_grid_and_the_console_open_their_own_page_of_one_settings_window(cx: &mut TestAppContext) {
    const OF_GRID: &str = "zebra_rows";
    const OF_CONSOLE: &str = "open_results_in_new_tab";
    let (source, mut commands) = Backend::fake();
    let (workspace, main) = open_with(source.clone(), cx);
    let output = workspace.read_with(main, |workspace, _| workspace.output().clone());
    output.update(main, |output, cx| output.open_table(source, "s", "t", cx));
    let mut sent = std::iter::from_fn(|| commands.try_recv().ok());
    let opened = sent.find_map(|command| match command {
        Command::Browse(BrowseCommand::OpenTable(_, _, reply)) => Some(reply),
        _ => None,
    });
    let reply = opened.expect("the table opens");
    reply.send(Ok(page(&["1"], false))).expect("the grid waits");

    let from_grid = |main: &mut VisualTestContext| {
        main.run_until_parked();
        click("view-as", main);
        main.run_until_parked();
        click("grid-settings", main);
    };
    let from_console = |main: &mut VisualTestContext| {
        main.run_until_parked();
        main.update(|window, cx| {
            window.render_frame(cx);
            window.right_click("editor", cx);
        });
        main.run_until_parked();
        click("console-settings", main);
    };

    from_grid(main);
    assert!(shows_setting(OF_GRID, main));
    assert!(!shows_setting(OF_CONSOLE, main));

    from_console(main);
    assert!(shows_setting(OF_CONSOLE, main));
    assert!(!shows_setting(OF_GRID, main));

    // A search that leaves the page out does not keep it from showing.
    let settings = &mut window_called("Settings", main).expect("the window is open");
    click("settings-search", settings);
    settings.simulate_input("theme");
    assert!(!shows_setting(OF_CONSOLE, main));
    main.update(|window, _| window.activate_window());
    from_grid(main);
    assert!(shows_setting(OF_GRID, main));

    // Without a page of its own to show, the window keeps the one it has.
    click("open-settings", main);
    assert!(shows_setting(OF_GRID, main));
    assert_eq!(main.windows().len(), 2);
    let settings = &mut window_called("Settings", main).expect("the window is open");
    assert!(settings.update(|window, _| window.is_window_active()));
}

/// Adds the tab to the first group, before the others.
fn add_tab(name: &str, state: &mut PanelState) -> bool {
    if let PanelInfo::Tabs { active_index } = &mut state.info {
        *active_index += 1;
        state.children.insert(0, PanelState::new(name));
        return true;
    }
    state.children.iter_mut().any(|child| add_tab(name, child))
}

#[gpui_kit::test]
fn a_layout_with_tabs_that_are_windows_now_opens_without_them(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    click("new-console", cx);
    let layout = workspace.read_with(cx, |workspace, cx| workspace.layout(cx));
    let mut old = layout.clone();
    for name in ["SettingsPanel", "DataSourcesPanel", "TableDesigner"] {
        assert!(add_tab(name, &mut old.center));
    }

    cx.update(|window, cx| {
        workspace
            .update(cx, |workspace, cx| workspace.restore(old, window, cx))
            .expect("the layout loads");
    });

    let restored = workspace.read_with(cx, |workspace, cx| workspace.layout(cx));
    assert_eq!(restored.center, layout.center);
    assert_eq!(cx.windows().len(), 1);
}

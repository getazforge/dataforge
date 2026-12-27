//! Bringing closed tabs back.

use gpui_kit::TestAppContext;
use gpui_kit::component::input::Position;

use super::*;

#[gpui_kit::test]
fn reopening_walks_back_through_the_closed_consoles(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    for (number, text) in [(2, "select 2;\nselect 22;"), (3, "select 3;")] {
        press("new-console", cx);
        write(&workspace, text, cx);
        cx.update(|window, cx| {
            let console = workspace.read(cx).editors().read(cx).consoles[&number]
                .panel
                .clone();
            console.update(cx, |console, cx| {
                console.bind(format!("source {number}"));
                console.editor().update(cx, |editor, cx| {
                    editor.set_cursor_position(Position::new(0, number as u32), window, cx);
                });
            });
        });
    }
    let before = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).saved_tabs(cx)
    });
    choose(Tab::Console(2), CLOSE, cx);
    choose(Tab::Console(3), CLOSE, cx);
    closed_sessions(&mut commands, cx);

    choose(Tab::Console(1), REOPEN, cx);
    assert_eq!(tabs(&workspace, cx)[0], ["Console 1", "Console 3"]);
    choose(Tab::Console(1), REOPEN, cx);
    assert_eq!(
        tabs(&workspace, cx)[0],
        ["Console 1", "Console 3", "Console 2"]
    );

    let after = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).saved_tabs(cx)
    });
    assert_eq!(
        after,
        [before[0].clone(), before[2].clone(), before[1].clone()]
    );
    assert!(!enabled(Tab::Console(1), cx)[4]);

    // The console brought back last runs on a session no closed one had.
    press("run", cx);
    let ran_on = sent(&mut commands, cx)
        .into_iter()
        .find_map(|command| match command {
            QueryCommand::Run { console, .. } => Some(console),
            _ => None,
        });
    assert_eq!(ran_on, Some(5));
}

#[gpui_kit::test]
fn reopening_brings_back_the_settings_and_data_sources_tabs(cx: &mut TestAppContext) {
    let (workspace, _commands, cx) = open(cx);
    press("open-settings", cx);
    press("open-data-sources", cx);
    choose(Tab::Settings, CLOSE, cx);
    choose(Tab::DataSources, CLOSE, cx);

    choose(Tab::Console(1), REOPEN, cx);
    choose(Tab::Console(1), REOPEN, cx);

    assert_eq!(
        tabs(&workspace, cx)[0],
        ["Console 1", "DataSourcesPanel", "SettingsPanel"]
    );
    assert!(!enabled(Tab::Console(1), cx)[4]);
}

#[gpui_kit::test]
fn a_tab_opened_again_meanwhile_is_not_offered(cx: &mut TestAppContext) {
    let (_, _commands, cx) = open(cx);
    press("open-settings", cx);
    choose(Tab::Settings, CLOSE, cx);
    press("open-settings", cx);

    assert!(!enabled(Tab::Settings, cx)[4]);
}

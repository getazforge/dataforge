//! Bringing closed tabs back.

use df_driver_api::Engine;
use gpui_kit::TestAppContext;
use gpui_kit::component::input::Position;

use super::*;
use crate::backend::SourceKey;

#[gpui_kit::test]
fn reopening_walks_back_through_the_closed_consoles(cx: &mut TestAppContext) {
    let (first, _commands) = Backend::fake();
    let [second, third] = [2, 3].map(|number| {
        let key = SourceKey::read(&number.to_string()).expect("a number");
        Backend::fake_as(key, &format!("source {number}"), Engine::Postgres)
    });
    let backends = [&first, &second.0, &third.0].map(Backend::clone);
    let (workspace, cx) = open_in(Vec::from(backends.clone()), None, cx);
    for (number, text) in [(2, "select 2;\nselect 22;"), (3, "select 3;")] {
        press("new-console", cx);
        write(&workspace, text, cx);
        cx.update(|window, cx| {
            let console = workspace.read(cx).editors().read(cx).consoles[&number]
                .panel
                .clone();
            console.update(cx, |console, cx| {
                console.set_backend(backends[number as usize - 1].clone(), cx);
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

    // The console brought back last runs on its own source, on a session no closed one had.
    let (_, mut commands) = second;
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

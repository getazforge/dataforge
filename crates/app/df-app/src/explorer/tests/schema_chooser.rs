//! The badge that counts the schemas, and the popover that chooses them.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext};

use super::{Commands, SEP, browse, objects, press};
use crate::backend::{Backend, BrowseCommand};
use crate::data_sources::tests::{click, label, shows, type_text};
use crate::explorer::Node;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in};
use df_core::ObjectKind;

const NAMES: [&str; 3] = ["audit", "public", "sales"];

fn open<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Commands, &'a mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake();
    let (workspace, cx) = open_in(backend, Some(folder.0.clone()), cx);
    answer_schemas(&NAMES, &mut commands, cx);
    (workspace, commands, cx)
}

fn answer_schemas(names: &[&str], commands: &mut Commands, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let BrowseCommand::Schemas(reply) = browse(commands) else {
        panic!("expected the schema list");
    };
    let names = names.iter().map(|name| name.to_string()).collect();
    reply.send(Ok(names)).expect("the panel waits");
    cx.run_until_parked();
}

fn schema(name: &str) -> SharedString {
    format!("s{SEP}{name}").into()
}

fn checkbox(name: &str) -> SharedString {
    format!("schema-shown-{name}").into()
}

fn shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let names = NAMES.into_iter();
    names.filter(|name| shows(schema(name), cx)).collect()
}

/// Whether All schemas is checked, or `None` when it is between.
fn all(cx: &mut VisualTestContext) -> Option<bool> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let all = window.find("schemas-all");
        (all.indeterminate() != Some(true)).then(|| all.checked() == Some(true))
    })
}

#[gpui_kit::test]
fn a_schema_hides_and_shows_at_once_and_nothing_is_sent(cx: &mut TestAppContext) {
    let folder = Folder::new("chooser-toggle");
    let (_, mut commands, cx) = open(&folder, cx);
    assert_eq!(label("schema-chooser", cx).as_deref(), Some("3 of 3"));

    press("schema-chooser", cx);
    // The badge's node neither closed nor was selected.
    assert_eq!(shown(cx), NAMES);
    assert_eq!(all(cx), Some(true));

    click(checkbox("public"), cx);
    assert_eq!(shown(cx), ["audit", "sales"]);
    assert_eq!(label("schema-chooser", cx).as_deref(), Some("2 of 3"));
    assert_eq!(all(cx), None);
    click(checkbox("public"), cx);
    assert_eq!(shown(cx), NAMES);

    click("schemas-all", cx);
    assert_eq!(shown(cx), [""; 0]);
    assert!(shows("hidden", cx));
    click("schemas-all", cx);
    assert_eq!(shown(cx), NAMES);

    cx.simulate_keystrokes("escape");
    assert!(!shows("schemas-all", cx));
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn the_search_narrows_the_list_and_a_refresh_finds_new_schemas(cx: &mut TestAppContext) {
    let folder = Folder::new("chooser-search");
    let (_, mut commands, cx) = open(&folder, cx);
    press("schema-chooser", cx);
    click(checkbox("audit"), cx);

    // The field had the focus until the click; it takes it back.
    press("schemas-refresh", cx);
    answer_schemas(&["audit", "fresh", "public", "sales"], &mut commands, cx);
    assert!(shows(schema("fresh"), cx) && !shows(schema("audit"), cx));
    assert_eq!(label("schema-chooser", cx).as_deref(), Some("3 of 4"));
    cx.simulate_keystrokes("escape");

    press("schema-chooser", cx);
    type_text("FRE", cx);
    assert!(shows(checkbox("fresh"), cx) && !shows(checkbox("public"), cx));
}

#[gpui_kit::test]
fn hidden_schemas_stay_hidden_in_the_next_window_until_one_is_revealed(cx: &mut TestAppContext) {
    let folder = Folder::new("chooser-restart");
    let (_, _commands, window) = open(&folder, cx);
    press("schema-chooser", window);
    click(checkbox("sales"), window);

    let (workspace, mut commands, window) = open(&folder, cx);
    assert_eq!(shown(window), ["audit", "public"]);

    // Listed while it was shown, its objects are still found once it is hidden.
    press("schema-chooser", window);
    click(checkbox("sales"), window);
    window.simulate_keystrokes("escape");
    click(schema("sales"), window);
    let BrowseCommand::Schema(_, reply) = browse(&mut commands) else {
        panic!("expected the schema's objects");
    };
    reply.send(Ok(objects())).expect("the panel waits");
    press("schema-chooser", window);
    click(checkbox("sales"), window);
    window.simulate_keystrokes("escape");
    assert_eq!(shown(window), ["audit", "public"]);
    window.update(|window, cx| {
        let explorer = workspace.read(cx).explorer().clone();
        let node = Node {
            kind: ObjectKind::Table,
            schema: "sales".into(),
            name: "t".into(),
            routine: None,
        };
        explorer.update(cx, |explorer, cx| explorer.reveal(&node, window, cx));
    });
    assert!(shows(
        SharedString::from(format!("t{SEP}sales{SEP}t")),
        window
    ));

    let (_, _commands, window) = open(&folder, cx);
    assert_eq!(shown(window), NAMES);
}

#[gpui_kit::test]
fn without_a_database_level_the_badge_is_on_the_source(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake_on(df_driver_api::Engine::MySql);
    let (_, cx) = open_in(backend, None, cx);
    assert_eq!(label("schema-chooser", cx), None);
    answer_schemas(&NAMES, &mut commands, cx);

    press("schema-chooser", cx);
    click(checkbox("audit"), cx);
    assert_eq!(shown(cx), ["public", "sales"]);
}

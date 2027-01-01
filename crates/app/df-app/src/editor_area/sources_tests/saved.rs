//! The sources as they are saved: the tabs they had, and what a change of them does to
//! those that are open.

use super::*;
use crate::data_sources::tests::{sources_open, sources_window, type_text};

fn save(store: &ProfileStore, name: &str) {
    let saved = profile(name, Engine::Postgres, 1, PasswordStorage::Session);
    store.save(&saved, None).expect("the folder is writable");
}

pub(super) fn store(folder: &Folder) -> ProfileStore {
    profile_store(&folder.0, Arc::new(MemoryStore::default()))
}

pub(super) fn tab(source: &str, text: &str) -> SavedTab {
    SavedTab {
        data_source: source.to_owned(),
        text: text.to_owned(),
        caret: Caret { line: 1, column: 1 },
    }
}

/// A window on the sources `a`, `b` and `c` as saved, with these tabs from last time.
pub(super) fn open_saved<'a>(
    folder: &Folder,
    tabs: &[SavedTab],
    cx: &'a mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<Sources>,
    &'a mut VisualTestContext,
) {
    let saved = store(folder);
    for name in ["a", "b", "c"] {
        save(&saved, name);
    }
    let projects = WorkspaceStore::new(&folder.0);
    projects.save(DEFAULT_PROJECT, tabs).expect("it is saved");
    let sources = Sources::unserved(Some(saved));
    let (workspace, cx) = open_in(sources, Some(folder.0.clone()), cx);
    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    (workspace, sources, cx)
}

fn take(sources: &Entity<Sources>, name: &str, cx: &mut VisualTestContext) -> Commands {
    sources.update(cx, |sources, _| sources.take_requests(name))
}

fn reload(sources: &Entity<Sources>, renamed: &[(&str, &str)], cx: &mut VisualTestContext) {
    let renamed = renamed.iter();
    let renamed: Vec<_> = renamed
        .map(|(from, to)| (from.to_string(), to.to_string()))
        .collect();
    sources.update(cx, |sources, cx| sources.reload(&renamed, cx));
    cx.run_until_parked();
}

/// The ids in the explorer of the sources, in order, by name.
pub(super) fn roots(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(String, String)> {
    workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        let sources = explorer.sources();
        sources
            .map(|source| (source.source_name(), source.key().to_string()))
            .collect()
    })
}

#[gpui_kit::test]
fn each_saved_tab_comes_back_on_its_own_source(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-saved-tabs");
    // The last is from before a tab had its source saved.
    let tabs = [tab("b", "select 'b'"), tab("", "select 'any'")];
    let (workspace, sources, cx) = open_saved(&folder, &tabs, cx);

    let connects = |commands: Vec<Command>| {
        let mut commands = commands.into_iter();
        commands.any(|command| matches!(command, Command::Browse(BrowseCommand::Schemas(_))))
    };
    let [mut a, mut b, mut c] = ["a", "b", "c"].map(|name| take(&sources, name, cx));
    assert!(connects(asked(&mut a, cx)) && connects(asked(&mut b, cx)));
    assert!(asked(&mut c, cx).is_empty(), "no tab is on it");

    click("run", cx);
    assert_eq!(runs(&mut b, cx), ["select 'b'"]);
    assert!(runs(&mut a, cx).is_empty());
    let tabs = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).saved_tabs(cx)
    });
    assert_eq!([&tabs[0].data_source, &tabs[1].data_source], ["b", "a"]);
}

#[gpui_kit::test]
fn a_deleted_source_leaves_its_tabs_without_one(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-deleted");
    let (workspace, sources, cx) = open_saved(&folder, &[tab("b", CHANGE)], cx);
    let [mut a, mut b] = ["a", "b"].map(|name| take(&sources, name, cx));
    connect(&mut b, cx);
    let root_b = roots(&workspace, cx)[1].1.clone();
    open_table(&root_b, &mut b, cx);
    begin(&mut b, cx);

    store(&folder).delete("b").expect("it is saved");
    reload(&sources, &[], cx);

    // The transaction that was open went with it, and says so.
    let notices = cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notices = log.read(cx).notices().iter();
        let titles = notices.map(|notice| notice.title.to_string());
        titles.collect::<Vec<_>>()
    });
    assert_eq!(notices, ["Transaction rolled back"]);
    assert!(!shows(root(&root_b), cx));
    assert_eq!(console_source(&workspace, cx), "b");
    let told = asked(&mut a, cx);
    assert!(
        matches!(told.as_slice(), [Command::Take(_)]),
        "how it is saved"
    );
    asked(&mut b, cx);

    // Nothing runs, there or on the sources that are left.
    click("run", cx);
    assert!(asked(&mut b, cx).is_empty());
    assert!(asked(&mut a, cx).is_empty());
    assert_eq!(table(&workspace, cx), ("s.t [b]".into(), false));

    // The console stays without one until another is chosen for it.
    choose_source(0, cx);
    assert_eq!(console_source(&workspace, cx), "a");
    click("run", cx);
    assert_eq!(runs(&mut a, cx), [CHANGE]);
}

#[gpui_kit::test]
fn the_tree_follows_the_saved_sources_and_keeps_what_is_expanded(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-followed");
    let (workspace, sources, cx) = open_saved(&folder, &[tab("b", "")], cx);
    let mut b = take(&sources, "b", cx);
    connect(&mut b, cx);
    let before = roots(&workspace, cx);
    let schema = node(&before[1].1, &format!("s{SEP}s"));
    let tables = node(&before[1].1, &format!("g{SEP}s{SEP}tables"));
    click(schema, cx);
    assert!(shows(tables.clone(), cx));
    asked(&mut b, cx);

    let saved = store(&folder);
    save(&saved, "z");
    for name in ["a", "b"] {
        saved.delete(name).expect("it is saved");
    }
    save(&saved, "new");
    reload(&sources, &[("b", "z")], cx);

    let names: Vec<_> = roots(&workspace, cx);
    let names: Vec<_> = names.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["c", "new", "z"]);
    assert_eq!(roots(&workspace, cx)[2].1, before[1].1);
    assert!(shows(tables, cx), "still expanded");
    assert_eq!(console_source(&workspace, cx), "z");
    // The next session opens as it is saved now; what is listed is not read again.
    assert!(matches!(asked(&mut b, cx).as_slice(), [Command::Take(_)]));

    // Its console and its tree are still those of one session.
    let expected = objects().tables.len();
    let listed = workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        let mut listed = explorer.listed(key(&before[1].1));
        listed.next().map(|(_, objects)| objects.tables.len())
    });
    assert_eq!(listed, Some(expected));
}

/// A window with `s.t` of `b` open and one change waiting, and one with the form of `b`.
pub(super) fn open_form_of_b<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Workspace>,
    Commands,
    &'static mut VisualTestContext,
    &'a mut VisualTestContext,
) {
    let (workspace, sources, cx) = open_saved(folder, &[tab("b", CHANGE)], cx);
    let mut b = take(&sources, "b", cx);
    connect(&mut b, cx);
    let root_b = roots(&workspace, cx)[1].1.clone();
    open_table(&root_b, &mut b, cx);
    click("open-data-sources", cx);
    let form = sources_window(cx);
    click(("data-source", 1_usize), form);
    (workspace, b, form, cx)
}

/// Types `text` over what the input `id` holds.
pub(super) fn retype(id: &'static str, text: &str, cx: &mut VisualTestContext) {
    click(id, cx);
    cx.simulate_keystrokes("secondary-a");
    type_text(text, cx);
}

/// Where the tables asked for since the last call are answered.
fn tables_asked(
    commands: &mut Commands,
    cx: &mut VisualTestContext,
) -> Vec<oneshot::Sender<Result<Page, CoreError>>> {
    let asked = asked(commands, cx).into_iter();
    let tables = asked.filter_map(|command| match command {
        Command::Browse(BrowseCommand::OpenTable(schema, table, reply)) => {
            assert_eq!((schema.as_str(), table.as_str()), ("s", "t"));
            Some(reply)
        }
        _ => None,
    });
    tables.collect()
}

/// One row, with nothing waiting.
fn page() -> Page {
    Page::from(RowWindow {
        columns: Vec::new(),
        rows: vec![Vec::new()],
        first_row: 0,
        has_more: false,
    })
}

pub(super) fn port_of_b(folder: &Folder) -> u16 {
    let saved = store(folder).load("b").expect("it is saved");
    saved.profile.config.port
}

#[gpui_kit::test]
fn applying_asks_before_it_drops_changes_and_the_table_loads_again(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-apply-asks");
    let (workspace, mut b, form, cx) = open_form_of_b(&folder, cx);
    retype("source-port", "2", form);

    for button in ["source-apply", "source-ok"] {
        click(button, form);
        assert_eq!(
            label("pending-question", form).as_deref(),
            Some("s.t has pending changes")
        );
        click("pending-cancel", form);
        assert_eq!(port_of_b(&folder), 1);
        assert_eq!(table(&workspace, cx), ("s.t [b]".into(), true));
        assert!(shows("source-apply", form), "the form stays as it was");
    }
    assert!(asked(&mut b, cx).is_empty());

    click("source-apply", form);
    click("pending-discard", form);
    assert_eq!(port_of_b(&folder), 2);
    let mut opened = tables_asked(&mut b, cx);
    assert_eq!(opened.len(), 1);
    let sent = opened.remove(0).send(Ok(page()));
    sent.expect("the grid waits");
    assert_eq!(table(&workspace, cx), ("s.t [b]".into(), false));
    assert!(shows("reload-rows", cx));

    // With nothing to lose it asks nothing, and OK closes the window.
    retype("source-port", "3", form);
    click("source-ok", form);
    assert!(!sources_open(cx));
    assert_eq!(port_of_b(&folder), 3);
    assert_eq!(tables_asked(&mut b, cx).len(), 1);
}

#[gpui_kit::test]
fn removing_a_source_or_closing_its_form_asks_about_all_that_is_open(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-remove-asks");
    let (workspace, mut b, form, cx) = open_form_of_b(&folder, cx);
    begin(&mut b, cx);
    click("source-delete", form);

    form.simulate_keystrokes("escape");
    click("close-sources-apply", form);
    let question = label("pending-question", form).expect("it asks");
    let lines: Vec<_> = question.lines().collect();
    assert_eq!(lines.len(), 2, "{question}");
    assert!(lines[0].ends_with("has an open transaction"));
    assert_eq!(lines[1], "s.t has pending changes");
    click("pending-cancel", form);
    assert!(store(&folder).load("b").is_ok());
    assert_eq!(table(&workspace, cx), ("s.t [b]".into(), true));

    click("source-apply", form);
    click("pending-discard", form);
    assert!(store(&folder).load("b").is_err());
    assert!(tables_asked(&mut b, cx).is_empty(), "it is gone");
    assert_eq!(table(&workspace, cx), ("s.t [b]".into(), false));
}

#[gpui_kit::test]
fn a_new_name_and_label_leave_the_open_table_and_its_changes_alone(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-rename-open");
    let (workspace, mut b, form, cx) = open_form_of_b(&folder, cx);
    asked(&mut b, cx);
    retype("source-name", "bb", form);
    click(("source-color", 2_usize), form);
    click("source-section-options", form);
    click(("source-environment", 2_usize), form);
    click("source-apply", form);

    assert!(!shows("pending-question", form));
    let label = store(&folder).label("bb").expect("it is saved");
    assert!(label.color.is_some() && label.environment.is_some());
    assert!(matches!(asked(&mut b, cx).as_slice(), [Command::Take(_)]));
    assert_eq!(table(&workspace, cx), ("s.t [bb]".into(), true));
}

#[gpui_kit::test]
fn a_table_loads_again_filtered_as_it_was_unless_the_user_disconnected(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-reload-filter");
    let (workspace, mut b, _, cx) = open_form_of_b(&folder, cx);
    let sources = workspace.read_with(cx, |workspace, _| workspace.sources().clone());
    let filtered = |b: &mut Commands, cx: &mut VisualTestContext| {
        let asked = asked(b, cx).into_iter();
        let mut filters = asked.filter_map(|command| match command {
            Command::Browse(BrowseCommand::ApplyFilter(filter, order, reply)) => {
                Some((filter, order, reply))
            }
            _ => None,
        });
        filters.next().expect("the table is filtered")
    };
    let on_port = |port: u16| {
        let saved = profile("b", Engine::Postgres, port, PasswordStorage::Session);
        store(&folder).save(&saved, None).expect("it is written");
    };
    retype("grid-where", "id = 1", cx);
    retype("grid-order", "id desc", cx);
    cx.simulate_keystrokes("enter");
    let (_, _, reply) = filtered(&mut b, cx);
    reply.send(Ok(page())).expect("the grid waits");
    cx.run_until_parked();

    // It also outlives a change that does not connect.
    on_port(2);
    reload(&sources, &[], cx);
    let refused = Err(CoreError::UnexpectedResult("refused".into()));
    let sent = tables_asked(&mut b, cx).remove(0).send(refused);
    sent.expect("the grid waits");
    on_port(3);
    reload(&sources, &[], cx);
    let sent = tables_asked(&mut b, cx).remove(0).send(Ok(page()));
    sent.expect("the grid waits");
    let (filter, order, _) = filtered(&mut b, cx);
    assert_eq!((filter.as_str(), order.as_str()), ("id = 1", "id desc"));

    let key_b = key(&roots(&workspace, cx)[1].1);
    sources.update(cx, |sources, cx| sources.disconnect(key_b, cx));
    on_port(4);
    reload(&sources, &[], cx);
    assert!(tables_asked(&mut b, cx).is_empty());
}

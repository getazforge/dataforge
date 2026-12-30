//! The sources as they are saved: the tabs they had, and what a change of them does to
//! those that are open.

use super::*;

fn save(store: &ProfileStore, name: &str) {
    let saved = profile(name, Engine::Postgres, 1, PasswordStorage::Session);
    store.save(&saved, None).expect("the folder is writable");
}

fn store(folder: &Folder) -> ProfileStore {
    profile_store(&folder.0, Arc::new(MemoryStore::default()))
}

fn tab(source: &str, text: &str) -> SavedTab {
    SavedTab {
        data_source: source.to_owned(),
        text: text.to_owned(),
        caret: Caret { line: 1, column: 1 },
    }
}

/// A window on the sources `a`, `b` and `c` as saved, with these tabs from last time.
fn open_saved<'a>(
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
fn roots(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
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

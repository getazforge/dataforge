use df_core::{Comparison, CoreError};
use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, Engine, IndexDefinition, TableDefinition,
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, SharedString, TestAppContext, VisualTestContext};
use tokio::sync::oneshot;

use super::StructureCompare;
use crate::backend::{Backend, BrowseCommand, Command, StructureRequest};
use crate::explorer::tests::{Commands, SEP, browse, choose, dialog_open, label, press, schema_id};
use crate::palette::tests::keys;
use crate::windows::tests::window_where;
use crate::workspace::Workspace;
use crate::workspace::tests::open_with;

type Reply = oneshot::Sender<Result<Comparison, CoreError>>;

fn column(name: &str, type_name: &str) -> ColumnDefinition {
    ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        ..ColumnDefinition::default()
    }
}

fn table(name: &str, columns: &[ColumnDefinition]) -> (String, TableDefinition) {
    let definition = TableDefinition {
        ordinary: true,
        columns: columns.to_vec(),
        ..TableDefinition::default()
    };
    (name.to_owned(), definition)
}

/// `same` on both sides, `new` only in the origin, `old` only in the target, and `t` with a
/// column of another type, one more, an index less and a key nothing is said of.
fn comparison() -> Comparison {
    let id = || column("id", "integer");
    let mut origin = table("t", &[id(), column("price", "numeric")]);
    origin.1.constraints.push(ConstraintDefinition {
        name: "t_pkey".to_owned(),
        definition: "primary key (id)".to_owned(),
        references: None,
    });
    let mut target = table(
        "t",
        &[id(), column("price", "text"), column("gone", "text")],
    );
    target.1.indexes.push(IndexDefinition {
        schema: "b".to_owned(),
        name: "t_gone".to_owned(),
        table: "t".to_owned(),
        unique: false,
        method: "btree".to_owned(),
        elements: "(gone)".to_owned(),
        comment: None,
        tablespace: None,
        clustered: false,
        replica_identity: false,
    });
    Comparison::of(
        (
            "s",
            vec![table("new", &[id()]), table("same", &[id()]), origin],
        ),
        (
            "b",
            vec![table("old", &[id()]), table("same", &[id()]), target],
        ),
        vec!["parted".to_owned()],
    )
}

const RETYPE: &str = "alter table b.t alter column price type numeric;";
const CREATE: &str = "create table b.new (\n    id integer\n);";

fn schema(name: &str) -> SharedString {
    format!("0{SEP}s{SEP}{name}").into()
}

/// The explorer of a source of `engine` with these schemas, all closed.
fn listing<'a>(
    schemas: &[&str],
    engine: Engine,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Commands, &'a mut VisualTestContext) {
    let (backend, mut commands) = Backend::fake_on(engine);
    let (workspace, cx) = open_with(backend, cx);
    let BrowseCommand::Schemas(reply) = browse(&mut commands) else {
        panic!("expected the schema list");
    };
    let schemas = schemas.iter().map(|&name| name.to_owned()).collect();
    reply.send(Ok(schemas)).expect("the panel waits");
    cx.run_until_parked();
    (workspace, commands, cx)
}

fn click_with(id: SharedString, modifiers: Modifiers, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    });
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

fn asked(commands: &mut Commands, cx: &mut VisualTestContext) -> (StructureRequest, Reply) {
    cx.run_until_parked();
    loop {
        match browse(commands) {
            BrowseCommand::CompareStructure(request, reply) => return (request, reply),
            // The explorer lists what it shows meanwhile.
            BrowseCommand::Schema(..) => {}
            _ => panic!("expected a compare"),
        }
    }
}

fn compares(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<Entity<StructureCompare>> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        workspace.windows().read(cx).structures()
    })
}

fn compare_window(cx: &mut TestAppContext) -> &'static mut VisualTestContext {
    let window = window_where(|title| title.starts_with("Compare "), cx);
    let window = window.expect("the window is open").into_mut();
    // Focus listeners only run in the active window.
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    window
}

/// The window that compares `s` with `b`, once the server has answered.
fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Commands,
    Entity<StructureCompare>,
    &'static mut VisualTestContext,
) {
    let (workspace, mut commands, main) = listing(&["b", "s"], Engine::Postgres, cx);
    choose(schema_id(), "compare_structure", main);
    press("compare-start", main);
    let (request, reply) = asked(&mut commands, main);
    assert_eq!([request.origin, request.target], ["s", "b"]);
    let [compare] = &compares(&workspace, main)[..] else {
        panic!("one window opens");
    };
    let compare = compare.clone();
    assert!(reply.send(Ok(comparison())).is_ok(), "the window waits");
    (workspace, commands, compare, compare_window(main))
}

/// What each row says, from top to bottom.
fn rows(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let rows = (0..).map_while(|ix| window.try_find(("compare-row", ix as usize)));
        rows.map(|row| row.label().unwrap_or_default().to_owned())
            .collect()
    })
}

fn click_row(id: &'static str, row: usize, cx: &mut VisualTestContext) {
    crate::data_sources::tests::click((id, row), cx);
}

fn script(compare: &Entity<StructureCompare>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    compare.read_with(cx, |compare, cx| {
        compare.script.read(cx).value().to_string()
    })
}

fn sent_script(
    commands: &mut Commands,
) -> Option<(String, oneshot::Sender<Result<(), CoreError>>)> {
    std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::RunScript(confirmation, reply)) => {
            Some((confirmation.script().to_owned(), reply))
        }
        _ => None,
    })
}

#[gpui_kit::test]
fn the_trees_show_what_differs_and_what_was_not_compared(cx: &mut TestAppContext) {
    let (_, _commands, _, cx) = open(cx);
    let table_t = [
        "t (changed)",
        "price numeric text (changed)",
        "gone text (extra)",
        "t_gone btree (gone) (extra)",
        "keys and checks (not compared)",
    ];
    let mut differing = vec!["new (missing)"];
    differing.extend(table_t);
    differing.extend(["old (extra)", "parted (not compared)"]);
    assert_eq!(rows(cx), differing);

    press("compare-identical", cx);
    let mut every = vec!["new (missing)", "same (identical)", "t (changed)"];
    every.push("id integer integer (identical)");
    every.extend(&table_t[1..]);
    every.extend(["old (extra)", "parted (not compared)"]);
    assert_eq!(rows(cx), every);

    press("compare-collapse", cx);
    assert_eq!(rows(cx).len(), 5);
    press("compare-expand", cx);
    // The columns of `new`, `same` and `old` too.
    assert_eq!(rows(cx).len(), every.len() + 3);
}

#[gpui_kit::test]
fn the_script_has_what_is_ticked_and_drops_only_when_asked(cx: &mut TestAppContext) {
    let (_, _commands, compare, cx) = open(cx);
    assert_eq!(script(&compare, cx), format!("{RETYPE}\n{CREATE}"));
    // Dropping `old` is not in the script, so there is nothing to tick.
    click_row("compare-tick", 6, cx);
    assert_eq!(script(&compare, cx), format!("{RETYPE}\n{CREATE}"));

    click_row("compare-tick", 0, cx);
    assert_eq!(script(&compare, cx), RETYPE);

    press("compare-drops", cx);
    let with_drops = format!(
        "drop index b.t_gone;\n{RETYPE}\ndrop table b.old;\nalter table b.t drop column gone;"
    );
    assert_eq!(script(&compare, cx), with_drops);
    // All of `t` at once.
    click_row("compare-tick", 1, cx);
    assert_eq!(script(&compare, cx), "drop table b.old;");

    press("compare-tick-all", cx);
    assert!(script(&compare, cx).contains(CREATE));
    press("compare-tick-all", cx);
    assert_eq!(script(&compare, cx), "");
}

#[gpui_kit::test]
fn a_column_takes_its_index_out_of_the_script_and_back(cx: &mut TestAppContext) {
    let (_, _commands, compare, cx) = open(cx);
    press("compare-drops", cx);
    let all = script(&compare, cx);
    // `gone`, and then its index, which cannot be ticked without it.
    for row in [3, 4] {
        click_row("compare-tick", row, cx);
        let without = script(&compare, cx);
        assert!(!without.contains("gone"), "{without}");
    }
    click_row("compare-tick", 3, cx);
    assert_eq!(script(&compare, cx), all);

    // An index unticked on its own stays out when the column comes back.
    for row in [4, 3, 3] {
        click_row("compare-tick", row, cx);
    }
    assert_eq!(
        script(&compare, cx),
        all.replace("drop index b.t_gone;\n", "")
    );
}

#[gpui_kit::test]
fn a_difference_the_script_cannot_remove_has_no_tick(cx: &mut TestAppContext) {
    let (workspace, mut commands, main) = listing(&["b", "s"], Engine::Postgres, cx);
    choose(schema_id(), "compare_structure", main);
    press("compare-start", main);
    let (_, reply) = asked(&mut commands, main);
    let mut identity = column("id", "integer");
    identity.default = ColumnDefault::Identity { always: true };
    let read = Comparison::of(
        ("s", vec![table("t", &[identity])]),
        ("b", vec![table("t", &[column("id", "integer")])]),
        Vec::new(),
    );
    assert!(reply.send(Ok(read)).is_ok());
    let compare = compares(&workspace, main).remove(0);
    let cx = compare_window(main);

    assert_eq!(rows(cx).len(), 2);
    click_row("compare-tick", 1, cx);
    compare.read_with(cx, |compare, _| {
        let left_out = compare.comparison().map(|read| read.left_out.len());
        assert_eq!(left_out, Some(0));
        assert!(!compare.has_script);
    });
}

#[gpui_kit::test]
fn the_keyboard_walks_ticks_and_opens_the_script(cx: &mut TestAppContext) {
    let (workspace, mut commands, compare, cx) = open(cx);
    keys("space", cx);
    assert_eq!(script(&compare, cx), RETYPE);
    keys("right", cx);
    assert_eq!(rows(cx)[1], "id integer (missing)");
    keys("down", cx);
    keys("left", cx);
    keys("left", cx);
    assert_eq!(rows(cx)[1], "t (changed)");

    keys("enter", cx);
    assert!(compares(&workspace, cx).is_empty());
    let text = workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        let console = console.expect("a console opens").read(cx);
        console.editor().read(cx).value().to_string()
    });
    assert_eq!(text, RETYPE);
    assert!(sent_script(&mut commands).is_none(), "nothing runs");
}

#[gpui_kit::test]
fn the_ddl_is_that_of_the_selected_table_on_each_side(cx: &mut TestAppContext) {
    let (_, _commands, compare, cx) = open(cx);
    let ddl = |cx: &mut VisualTestContext| {
        compare.read_with(cx, |compare, cx| {
            let [origin, target] = &compare.ddl;
            [origin, target].map(|editor| editor.read(cx).value().to_string())
        })
    };
    let new = "create table s.new (\n    id integer\n);\n";
    assert_eq!(ddl(cx), [new, ""]);

    click_row("compare-row", 2, cx);
    let [origin, target] = ddl(cx);
    assert!(origin.contains("price numeric"), "{origin}");
    assert!(target.contains("create table b.t"), "{target}");
    click_row("compare-row", 7, cx);
    assert_eq!(ddl(cx), ["", ""], "what was not compared was not kept");
}

#[gpui_kit::test]
fn execute_asks_runs_the_script_and_lists_the_target(cx: &mut TestAppContext) {
    let (workspace, mut commands, compare, cx) = open(cx);
    let shown = script(&compare, cx);
    press("compare-execute", cx);
    assert_eq!(label("production-statement", cx), Some(shown.clone()));
    press("production-cancel", cx);
    assert!(sent_script(&mut commands).is_none());

    press("compare-execute", cx);
    press("production-run", cx);
    let (sent, reply) = sent_script(&mut commands).expect("the script is sent");
    assert_eq!(sent, shown);
    // While it runs, Escape keeps the window and Cancel stops the script.
    keys("escape", cx);
    press("compare-cancel", cx);
    assert!(matches!(browse(&mut commands), BrowseCommand::StopAction));
    let refused = CoreError::UnexpectedResult("cancelled".into());
    reply.send(Err(refused)).expect("the window waits");
    let error = label("compare-error", cx).expect("the refusal shows");
    assert!(error.contains("cancelled"), "{error}");

    press("compare-execute", cx);
    press("production-run", cx);
    let (_, reply) = sent_script(&mut commands).expect("the script is sent");
    reply.send(Ok(())).expect("the window waits");
    assert!(compares(&workspace, cx).is_empty());
    assert!(matches!(
        browse(&mut commands),
        BrowseCommand::Schema(schema, _) if schema == "b"
    ));
}

#[gpui_kit::test]
fn stop_swap_and_closing_end_the_compare_under_way(cx: &mut TestAppContext) {
    use std::sync::atomic::Ordering::Relaxed;
    let (workspace, mut commands, _, cx) = open(cx);
    press("compare-swap", cx);
    let (first, _reply) = asked(&mut commands, cx);
    assert_eq!([&first.origin, &first.target], ["b", "s"]);
    press("compare-stop", cx);
    assert!(first.cancel.load(Relaxed));
    assert_eq!(label("compare-note", cx).as_deref(), Some("Stopped"));

    press("compare-again", cx);
    let (second, reply) = asked(&mut commands, cx);
    let refused = CoreError::UnexpectedResult("no".into());
    assert!(reply.send(Err(refused)).is_ok());
    assert!(label("compare-failed", cx).is_some());
    assert_eq!([&second.origin, &second.target], ["b", "s"]);

    press("compare-again", cx);
    let (third, _reply) = asked(&mut commands, cx);
    keys("escape", cx);
    assert!(compares(&workspace, cx).is_empty());
    assert!(third.cancel.load(Relaxed));
}

#[gpui_kit::test]
fn two_schemas_selected_are_compared_at_once_and_in_one_window(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = listing(&["a", "b", "s"], Engine::Postgres, cx);
    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    click_with(schema("a"), secondary, cx);
    click_with(schema("b"), secondary, cx);
    for node in ["b", "a"] {
        choose(schema(node), "compare_structure", cx);
        assert!(!dialog_open(cx));
        assert_eq!(compares(&workspace, cx).len(), 1);
    }
    let (request, _reply) = asked(&mut commands, cx);
    assert_eq!([request.origin, request.target], ["a", "b"]);

    // A schema out of the pair is asked about, and so is one of a pair that is no more.
    choose(schema("s"), "compare_structure", cx);
    assert!(dialog_open(cx));
    press("transfer-cancel", cx);
    click_with(schema("b"), secondary, cx);
    choose(schema("a"), "compare_structure", cx);
    assert!(dialog_open(cx));
}

#[gpui_kit::test]
fn only_a_postgresql_schema_with_another_beside_it_can_be_compared(cx: &mut TestAppContext) {
    for (engine, schemas, offered) in [
        (Engine::Postgres, &["s"][..], false),
        (Engine::MySql, &["b", "s"], false),
        (Engine::Postgres, &["b", "s"], true),
    ] {
        let (_, _commands, cx) = listing(schemas, engine, cx);
        choose(schema_id(), "compare_structure", cx);
        assert_eq!(dialog_open(cx), offered, "{engine:?} {schemas:?}");
    }
}

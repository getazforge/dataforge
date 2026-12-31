//! Importing a file into a table that the import creates.

use std::path::PathBuf;

use df_core::import::{ProposedColumn, Sample, SqlType};
use df_core::{CoreError, Field, Format, Part, Problem};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{SharedString, TestAppContext, VisualTestContext};

use super::tests::{begin, sample, show, stored, told};
use crate::backend::BrowseCommand;
use crate::data_sources::tests::type_text;
use crate::explorer::tests::{
    Commands, SEP, browse, choose, dialog_open, label, objects, open_listing, press, schema_id,
};

fn tables_id() -> SharedString {
    format!("0{SEP}g{SEP}s{SEP}tables").into()
}

/// `(code, skipped, day)`, proposed as an integer, a text and a date.
fn codes() -> Sample {
    let types = [SqlType::Integer, SqlType::Text, SqlType::Date];
    let names = ["code", "skipped", "day"].into_iter().zip(types);
    Sample {
        columns: names
            .map(|(name, sql_type)| ProposedColumn {
                name: name.to_owned(),
                sql_type,
            })
            .collect(),
        rows: sample(&["code", "skipped", "day"]).rows,
    }
}

/// Imports `file` from the menu of `node`, into the schema `s` that has the table `t`.
fn open<'a>(
    node: SharedString,
    file: &str,
    cx: &'a mut TestAppContext,
) -> (Commands, &'a mut VisualTestContext) {
    let (_, mut commands, cx) = open_listing(objects(), cx);
    choose(node, "import", cx);
    let path = PathBuf::from(file);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    let BrowseCommand::Schema(schema, reply) = browse(&mut commands) else {
        panic!("expected the names that are taken");
    };
    assert_eq!(schema, "s");
    reply.send(Ok(objects())).expect("the dialog waits");
    show(codes(), &mut commands, cx);
    (commands, cx)
}

/// Replaces what the field `id` holds.
fn fill(id: &'static str, text: &str, cx: &mut VisualTestContext) {
    press(id, cx);
    cx.simulate_keystrokes("secondary-a");
    type_text(text, cx);
}

fn script(cx: &mut VisualTestContext) -> Option<String> {
    label("import-script", cx)
}

#[gpui_kit::test]
fn a_file_becomes_a_table_with_the_types_chosen(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(schema_id(), "codes.csv", cx);
    assert_eq!(script(cx), None);
    press("import-sql", cx);
    let proposed = "create table s.codes (\n    code integer,\n    skipped text,\n    day date\n);";
    assert_eq!(script(cx).as_deref(), Some(proposed));

    // The first of the types offered.
    fill("import-type-0", "tex", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("import-type-0", 2_usize), cx);
    });
    fill("import-name-2", "on_day", cx);
    press("import-column-1", cx);
    fill("import-table", "made", cx);
    let chosen = "create table s.made (\n    code text,\n    on_day date\n);";
    assert_eq!(script(cx).as_deref(), Some(chosen));

    press("import-run", cx);
    let (sent, reply) = begin(&mut commands, cx);
    assert_eq!(sent.table.table, "made");
    assert_eq!((sent.format, sent.header), (Format::Csv, true));
    let columns = [Some("code".to_owned()), None, Some("on_day".to_owned())];
    assert_eq!(sent.columns, columns);
    let created = sent.create.expect("the table is new");
    let created = created.script(df_driver_api::Engine::Postgres);
    assert_eq!(created.expect("it can be written").script(), chosen);

    reply.send(Ok(stored(2))).expect("it is waited for");
    let done = ("Imported codes.csv".into(), "2 rows".into());
    assert_eq!(told(cx), Some(done));
    // The explorer shows the table.
    assert!(matches!(browse(&mut commands), BrowseCommand::Schema(schema, _) if schema == "s"));
}

/// MySQL may leave the table there.
#[gpui_kit::test]
fn a_failed_import_shows_what_is_left_of_the_schema(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(schema_id(), "codes.csv", cx);
    press("import-run", cx);
    let (_, reply) = begin(&mut commands, cx);
    let failed = reply.send(Err(CoreError::ImportCancelled));
    assert!(failed.is_ok(), "it is waited for");
    cx.run_until_parked();
    assert!(matches!(browse(&mut commands), BrowseCommand::Schema(schema, _) if schema == "s"));
}

#[gpui_kit::test]
fn a_taken_name_is_told_beside_it_and_not_sent(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(tables_id(), "t.csv", cx);
    let error = |cx: &mut VisualTestContext| label("import-table-error", cx);
    assert_eq!(error(cx).as_deref(), Some("Name taken"));
    press("import-run", cx);
    assert!(commands.try_recv().is_err());

    fill("import-table", "t2", cx);
    assert_eq!(error(cx), None);
    fill("import-name-1", "code", cx);
    let repeated = label("import-column-error-1", cx);
    assert_eq!(repeated.as_deref(), Some("Name taken"));
    press("import-run", cx);
    assert!(commands.try_recv().is_err());
}

#[gpui_kit::test]
fn a_refused_type_is_told_beside_it_until_it_changes(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(schema_id(), "codes.csv", cx);
    press("import-column-0", cx);
    fill("import-type-2", "nope", cx);
    press("import-run", cx);
    let BrowseCommand::Import(sent, reply) = browse(&mut commands) else {
        panic!("expected an import");
    };
    // The second of the table's columns is the third of the file's.
    let at = Problem {
        part: Some(Part::Column),
        position: 1,
        field: Field::Type,
    };
    let why = "type \"nope\" does not exist";
    let refused = sent.started.send(Err((at, why.to_owned())));
    refused.expect("the dialog waits");
    let answered = reply.send(Err(CoreError::ImportCancelled));
    assert!(answered.is_ok(), "the dialog waits");

    assert_eq!(label("import-column-error-2", cx).as_deref(), Some(why));
    assert_eq!(label("import-error", cx), None);
    press("import-run", cx);
    assert!(commands.try_recv().is_err());
    fill("import-type-2", "text", cx);
    assert_eq!(label("import-column-error-2", cx), None);
    press("import-run", cx);
    begin(&mut commands, cx);
}

#[gpui_kit::test]
fn an_import_that_never_starts_keeps_its_form(cx: &mut TestAppContext) {
    let (mut commands, cx) = open(schema_id(), "codes.csv", cx);
    fill("import-table", "made", cx);
    press("import-run", cx);
    let BrowseCommand::Import(sent, reply) = browse(&mut commands) else {
        panic!("expected an import");
    };
    // Cancel stops it, and does not close what it may still say.
    press("transfer-cancel", cx);
    assert!(dialog_open(cx));
    assert!(sent.cancel.load(std::sync::atomic::Ordering::Relaxed));
    drop(sent);
    let answered = reply.send(Err(CoreError::ImportCancelled));
    assert!(answered.is_ok(), "the dialog waits");
    let error = CoreError::ImportCancelled.to_string();
    assert_eq!(label("import-error", cx), Some(error));
    press("import-run", cx);
    assert_eq!(begin(&mut commands, cx).0.table.table, "made");
}

#[gpui_kit::test]
fn changes_are_not_lost_without_asking(cx: &mut TestAppContext) {
    let (_commands, cx) = open(schema_id(), "codes.csv", cx);
    fill("import-table", "made", cx);
    press("transfer-cancel", cx);
    press("transfer-keep", cx);
    cx.simulate_keystrokes("escape");
    assert!(dialog_open(cx));
    press("transfer-discard", cx);
    assert!(!dialog_open(cx));
}

#[gpui_kit::test]
fn nothing_changed_closes_at_once(cx: &mut TestAppContext) {
    let (_commands, cx) = open(tables_id(), "codes.csv", cx);
    cx.simulate_keystrokes("escape");
    assert!(!dialog_open(cx));
}

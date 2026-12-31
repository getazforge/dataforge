//! The export dialog: what it shows, what it asks for and what it remembers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use df_core::Format;
use df_driver_api::{Column, Engine, RowSet};
use gpui_kit::component::Root;
use gpui_kit::{AppContext, ClipboardItem, Empty, Entity, TestAppContext, VisualTestContext};

use super::export::{ExportSource, start_export};
use super::export_dialog::ExportView;
use crate::backend::{Backend, BrowseCommand, COPY_LIMIT, Command, TableRows};
use crate::dialog::open_dialog;
use crate::explorer::tests::{dialog_open, label, press};
use crate::{notifications, project_store, transfer};

/// A folder that removes itself.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("df-app-export-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("the folder is made");
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rows(count: usize) -> RowSet {
    let column = |name: &str| Column {
        name: name.into(),
        type_name: "int4".into(),
    };
    RowSet {
        columns: vec![column("id"), column("n")],
        rows: (1..=count)
            .map(|id| vec![Some(id.to_string()), None])
            .collect(),
        has_more: false,
    }
}

fn result(count: usize) -> ExportSource {
    ExportSource::Result(Engine::Postgres, Arc::new(rows(count)))
}

fn table(backend: Backend) -> ExportSource {
    let rows = TableRows {
        schema: "s".into(),
        table: "t".into(),
        filter: "id > 1".into(),
        order: String::new(),
    };
    ExportSource::Table(backend, rows)
}

fn window(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(cx.new(|_| Empty), window, cx));
    cx.update(|window, _| window.activate_window());
    cx
}

/// Opens the dialog, which starts what it is told to.
fn open(source: ExportSource, cx: &mut VisualTestContext) -> Entity<ExportView> {
    let view = cx.update(|window, cx| {
        let run = |source, format, to, cx: &mut gpui_kit::App| {
            start_export(source, format, to, cx).done.detach();
        };
        let view = cx.new(|cx| ExportView::new(source, Box::new(run), window, cx));
        open_dialog("Export".into(), &view, window, cx);
        view
    });
    cx.run_until_parked();
    view
}

fn set_path(view: &Entity<ExportView>, path: &Path, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let file = view.read(cx).file.clone();
        file.update(cx, |file, cx| file.set_path(path, window, cx));
    });
    cx.run_until_parked();
}

fn choose(view: &Entity<ExportView>, name: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let formats = transfer::formats(Engine::Postgres, cx);
        let (_, format) = formats
            .into_iter()
            .find(|(offered, _)| offered == name)
            .expect(name);
        view.update(cx, |view, cx| view.choose_format(format, window, cx));
    });
    cx.run_until_parked();
}

fn set_null(view: &Entity<ExportView>, text: &str, cx: &mut VisualTestContext) {
    press("export-null", cx);
    cx.update(|window, cx| {
        let input = view.read(cx).null_text.clone();
        input.update(cx, |input, cx| input.set_value("", window, cx));
    });
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn preview(view: &Entity<ExportView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| view.preview.join("\n"))
}

fn told(cx: &mut VisualTestContext) -> Option<(String, String)> {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let log = notifications::log(cx);
        let notice = log.read(cx).notices().last()?;
        let detail = notice.detail.clone().unwrap_or_default();
        Some((notice.title.to_string(), detail.to_string()))
    })
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui_kit::test]
fn the_preview_follows_every_option(cx: &mut TestAppContext) {
    let cx = window(cx);
    let view = open(result(12), cx);
    let csv = preview(&view, cx);
    assert!(
        csv.starts_with("id,n\n1,\n2,\n") && csv.ends_with("\n10,"),
        "{csv}"
    );

    press("export-header", cx);
    assert!(preview(&view, cx).starts_with("1,\n"));
    set_null(&view, "nil", cx);
    assert!(preview(&view, cx).starts_with("1,nil\n"));

    // What cannot be read back is neither shown nor written.
    set_null(&view, "a,b", cx);
    let error = "The NULL text can't hold the separator, the quote or a line break";
    assert_eq!(label("export-null-error", cx).as_deref(), Some(error));
    assert!(preview(&view, cx).ends_with("10,a"));
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    press("export-copy", cx);
    press("export-run", cx);
    assert!(dialog_open(cx));
    assert_eq!(clipboard(cx).as_deref(), Some("before"));

    choose(&view, "SQL INSERT", cx);
    assert!(preview(&view, cx).starts_with("insert into my_table (id, n) values ('1', null);\n"));
    assert_eq!(label("export-null-error", cx), None);
}

#[gpui_kit::test]
fn a_table_is_previewed_as_it_is_filtered_and_written_as_chosen(cx: &mut TestAppContext) {
    let folder = Folder::new("table");
    let (backend, mut commands) = Backend::fake();
    let cx = window(cx);
    let view = open(table(backend), cx);
    let Ok(Command::Browse(BrowseCommand::SampleTable(asked, reply))) = commands.try_recv() else {
        panic!("expected the first rows");
    };
    assert_eq!(
        (asked.table.as_str(), asked.filter.as_str()),
        ("t", "id > 1")
    );
    reply.send(Ok(rows(2))).expect("the dialog waits");
    cx.run_until_parked();
    choose(&view, "SQL INSERT", cx);
    assert!(preview(&view, cx).starts_with("insert into s.t (id, n)"));

    choose(&view, "TSV", cx);
    set_path(&view, &folder.0.join("t.tsv"), cx);
    press("export-header", cx);
    press("export-run", cx);
    assert!(!dialog_open(cx));
    let Ok(Command::Browse(BrowseCommand::Export(export, reply))) = commands.try_recv() else {
        panic!("expected an export");
    };
    assert_eq!(export.rows, asked);
    assert_eq!(export.path, folder.0.join("t.tsv"));
    let Format::Delimited(fields) = export.format else {
        panic!("expected delimited text");
    };
    assert_eq!((fields.separator, fields.header), ('\t', false));
    reply.send(Ok(2)).expect("it is waited for");
    assert_eq!(told(cx), Some(("Exported t.tsv".into(), "2 rows".into())));
}

#[gpui_kit::test]
fn a_copy_goes_to_the_clipboard_unless_it_is_too_large(cx: &mut TestAppContext) {
    let (backend, mut commands) = Backend::fake();
    let cx = window(cx);
    open(table(backend), cx);
    press("export-copy", cx);
    let text = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        Command::Browse(BrowseCommand::ExportText(_, reply)) => Some(reply),
        _ => None,
    });
    let answer = Ok(("id\n1\n".to_owned(), 1));
    let sent = text.expect("expected its text").send(answer);
    sent.expect("it is waited for");
    let done = ("Copied t to the clipboard".into(), "1 row".into());
    assert_eq!(told(cx), Some(done));
    assert_eq!(clipboard(cx).as_deref(), Some("id\n1\n"));

    let mut large = rows(1);
    large.rows[0][1] = Some("a".repeat(COPY_LIMIT));
    open(ExportSource::Result(Engine::Postgres, Arc::new(large)), cx);
    press("export-copy", cx);
    let why = "over 8 MB is too large to copy: export it to a file";
    assert_eq!(told(cx), Some(("Copy failed".into(), why.into())));
    assert_eq!(clipboard(cx).as_deref(), Some("id\n1\n"));
}

#[gpui_kit::test]
fn a_file_that_is_there_is_replaced_only_when_the_button_says_so(cx: &mut TestAppContext) {
    let folder = Folder::new("path");
    let taken = folder.0.join("taken.csv");
    std::fs::write(&taken, "before").expect("the file is written");
    let cx = window(cx);
    let view = open(result(1), cx);
    for (path, why) in [
        (PathBuf::from("t.csv"), "Not a full path"),
        (folder.0.clone(), "This is a folder"),
        (folder.0.join("none/t.csv"), "No such folder"),
    ] {
        set_path(&view, &path, cx);
        assert_eq!(label("export-path-error", cx).as_deref(), Some(why));
        press("export-run", cx);
        assert!(dialog_open(cx));
    }

    set_path(&view, &taken, cx);
    assert_eq!(label("export-path-error", cx), None);
    assert_eq!(label("export-run", cx).as_deref(), Some("Replace file"));
    // The extension follows the format.
    choose(&view, "JSON", cx);
    assert_eq!(label("export-run", cx).as_deref(), Some("Export"));
    choose(&view, "CSV", cx);
    assert_eq!(label("export-run", cx).as_deref(), Some("Replace file"));
    press("export-run", cx);
    let written = std::fs::read_to_string(&taken).expect("the file is read");
    assert_eq!(written, "id,n\n1,\n");
}

#[gpui_kit::test]
fn a_result_is_written_as_a_workbook_and_copied_as_tsv(cx: &mut TestAppContext) {
    let folder = Folder::new("xlsx");
    let cx = window(cx);
    let view = open(result(2), cx);
    choose(&view, "XLSX", cx);
    assert!(preview(&view, cx).starts_with("id→   n\n1→"));
    press("export-copy", cx);
    assert_eq!(told(cx).expect("it is told").1, "2 rows");
    assert_eq!(clipboard(cx).as_deref(), Some("id\tn\n1\t\n2\t\n"));

    let view = open(result(2), cx);
    let path = folder.0.join("r.xlsx");
    set_path(&view, &path, cx);
    choose(&view, "XLSX", cx);
    press("export-run", cx);
    assert_eq!(told(cx), Some(("Exported r.xlsx".into(), "2 rows".into())));
    let written = std::fs::read(&path).expect("the file is read");
    assert!(written.starts_with(b"PK"));

    let mut long = rows(1);
    long.rows[0][1] = Some("a".repeat(32_768));
    let view = open(ExportSource::Result(Engine::Postgres, Arc::new(long)), cx);
    let path = folder.0.join("long.xlsx");
    set_path(&view, &path, cx);
    choose(&view, "XLSX", cx);
    press("export-run", cx);
    let why = "row 1, column n: a cell of an XLSX file holds up to 32,767 characters";
    assert_eq!(told(cx), Some(("Export failed".into(), why.into())));
    assert!(!path.exists());
}

#[gpui_kit::test]
fn the_last_choice_is_there_the_next_time(cx: &mut TestAppContext) {
    let folder = Folder::new("remembered");
    let cx = window(cx);
    cx.update(|_, cx| project_store::open(Some(folder.0.clone()), "p", cx));
    let view = open(result(1), cx);
    choose(&view, "Pipe-separated", cx);
    press("export-header", cx);
    set_null(&view, "nil", cx);
    press("export-copy", cx);
    assert!(!dialog_open(cx));

    let view = open(result(1), cx);
    assert_eq!(preview(&view, cx), "1|nil");
    press("transfer-cancel", cx);
    assert!(!dialog_open(cx), "nothing was changed");
}

#[gpui_kit::test]
fn changes_are_not_lost_without_asking(cx: &mut TestAppContext) {
    let cx = window(cx);
    open(result(1), cx);
    press("export-header", cx);
    press("transfer-cancel", cx);
    assert!(dialog_open(cx));
    press("transfer-keep", cx);
    cx.simulate_keystrokes("escape");
    assert!(dialog_open(cx));
    press("transfer-discard", cx);
    assert!(!dialog_open(cx));
}

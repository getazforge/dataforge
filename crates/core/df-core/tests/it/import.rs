//! Files written by an export read back into a table, and files a table refuses. On SQLite
//! always, and on PostgreSQL when `DF_TEST_PG_PORT` is set. On MySQL and MariaDB when their
//! ports are, and `DF_TEST_MYSQL_CREATE_DATABASE` or `DF_TEST_MARIADB_CREATE_DATABASE`
//! says that the account may create `df_it_…` databases.

mod exact;
pub(crate) mod skipped;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::export::{ExportOptions, to_file};
use df_core::import::{ImportOptions, ImportReport, NewTable, OnError, SqlType, sample, to_table};
use df_core::transfer::TableId;
use df_core::{CoreError, CsvFormat, Field, Format, Part, TableDraft};
use df_driver_api::{Engine, ExecOutcome, Row, Session};

use crate::mysql::import::mysql_places;
use crate::mysql::support::DropOnExit;
use crate::postgres::copy::{Source, peak_memory};
use crate::sqlite::grid::{database, session as sqlite};

/// Values a file could lose or confuse: quotes, separators, line breaks, NULL beside the
/// empty text and beside its own name.
const NOTES: &str = "(1, 'plain'), (2, null), (3, ''), (4, 'NULL'), (5, 'a,b;c|d\te'), \
     (6, 'say \"it''s\"'), (7, 'one\ntwo\r\n\nthree'), (8, ' ñ 😀 '), (9, '\\N')";

pub(crate) struct Place {
    pub(crate) session: Box<dyn Session>,
    pub(crate) engine: Engine,
    pub(crate) schema: String,
    pub(crate) folder: PathBuf,
    /// Drops the schema.
    pub(crate) _source: Option<Source>,
    pub(crate) _database: Option<DropOnExit>,
}

impl Drop for Place {
    fn drop(&mut self) {
        // Best effort: it is under the build folder.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// An empty schema on each server there is.
async fn places(test: &str) -> Vec<Place> {
    let (folder, path) = database(&format!("import-{test}"));
    let mut places = vec![Place {
        session: Box::new(sqlite(&path).await),
        engine: Engine::Sqlite,
        schema: "main".to_owned(),
        folder,
        _source: None,
        _database: None,
    }];
    if let Some(source) = Source::create(&format!("import_{test}")).await {
        places.push(Place {
            session: crate::postgres::copy::session().await.unwrap(),
            engine: Engine::Postgres,
            schema: source.table.schema.clone(),
            folder: database(&format!("import-{test}-pg")).0,
            _source: Some(source),
            _database: None,
        });
    }
    places.extend(mysql_places(test).await);
    places
}

impl Place {
    pub(crate) async fn run(&mut self, sql: &str) {
        self.session.execute(sql, 0).await.expect(sql);
    }

    pub(crate) async fn rows(&mut self, sql: &str) -> Vec<Row> {
        match self.session.execute(sql, 100).await.expect(sql) {
            ExecOutcome::Rows(set) => set.rows,
            ExecOutcome::Command { .. } => panic!("{sql} returned no rows"),
        }
    }

    pub(crate) fn write(&self, text: &str) -> PathBuf {
        let path = self.folder.join("rows.csv");
        std::fs::write(&path, text).unwrap();
        path
    }

    pub(crate) async fn import(
        &mut self,
        path: &Path,
        table: &str,
        options: ImportOptions,
    ) -> Result<ImportReport, CoreError> {
        let table = TableId {
            schema: self.schema.clone(),
            table: table.to_owned(),
        };
        let (session, cancel) = (&mut *self.session, AtomicBool::new(false));
        to_table(
            session,
            self.engine,
            path,
            &table,
            options,
            &cancel,
            &mut |_| {},
        )
        .await
    }
}

pub(crate) fn options(format: Format) -> ImportOptions {
    ImportOptions {
        format,
        header: true,
        create: None,
        columns: Vec::new(),
        on_error: OnError::Abort,
    }
}

/// The built-in formats, those of a new user, and one with everything changed.
fn formats() -> Vec<Format> {
    let described = |separator, quote, header, null_text: &str| {
        Format::Delimited(CsvFormat {
            name: "Mine".to_owned(),
            separator,
            quote,
            header,
            null_text: null_text.to_owned(),
        })
    };
    let mut formats = vec![Format::Csv, Format::Tsv, Format::Json];
    let settings = df_core::Settings::default();
    formats.extend(settings.csv_formats.into_iter().map(Format::Delimited));
    formats.push(described(';', '\'', false, "NULL"));
    formats.push(described('\t', '"', true, "\\N"));
    formats
}

#[tokio::test]
async fn every_format_reads_back_what_it_wrote() {
    for mut place in places("formats").await {
        let schema = place.schema.clone();
        for table in ["notes", "back", "one", "one_back"] {
            let id = if table.starts_with("one") {
                ""
            } else {
                "id integer primary key, "
            };
            let create = format!("create table {schema}.{table} ({id}note text)");
            place.run(&create).await;
        }
        let mysql = place.engine.speaks_mysql();
        let notes = NOTES.replace('\\', if mysql { "\\\\" } else { "\\" });
        let fill = format!("insert into {schema}.notes values {notes}");
        place.run(&fill).await;
        let one = format!("insert into {schema}.one select note from {schema}.notes");
        place.run(&one).await;

        for format in formats() {
            for (from, to, order) in [("notes", "back", "id"), ("one", "one_back", "note")] {
                let path = place.folder.join("out.txt");
                let written = to_file(
                    &mut *place.session,
                    &format!("select * from {schema}.{from} order by {order}"),
                    &path,
                    ExportOptions {
                        format: format.clone(),
                        header: true,
                    },
                    &AtomicBool::new(false),
                    &mut |_| {},
                )
                .await
                .unwrap();
                let read = place.import(&path, to, options(format.clone())).await;
                assert_eq!(read.unwrap().imported, written, "{format:?}");

                let select = |table| format!("select * from {schema}.{table} order by {order}");
                let expected = place.rows(&select(from)).await;
                assert_eq!(place.rows(&select(to)).await, expected, "{format:?}");
                place.run(&format!("delete from {schema}.{to}")).await;
            }
        }
    }
}

/// The header is line 1, the first row lines 2 and 3, and the row refused line 4.
#[tokio::test]
async fn a_refused_row_names_its_line_and_nothing_is_stored() {
    for mut place in places("refused").await {
        let table = format!("{}.bad", place.schema);
        let create = format!("create table {table} (id integer primary key, note text not null)");
        place.run(&create).await;
        let mut refused = vec![
            // Its key is taken, which no server says of which row.
            ("1,again", "line 4, "),
            ("2,", "line 4, "),
            ("2", "line 4, the number of values is 1, not 2"),
            ("2,b,c", "line 4, the number of values is 3, not 2"),
        ];
        match place.engine {
            Engine::Sqlite => {}
            Engine::Postgres => refused.push(("x,b", "line 4, column id, invalid integer `x`")),
            _ => refused.push(("x,b", "line 4, column id, invalid int")),
        }
        for (bad, told) in refused {
            let path = place.write(&format!("id,note\n1,\"one\ntwo\"\n{bad}\n3,c\n"));
            let error = place.import(&path, "bad", options(Format::Csv)).await;
            let error = error.unwrap_err();
            assert!(matches!(error, CoreError::NothingImported(_)), "{error:?}");
            let error = error.to_string();
            let start = format!("no row was imported: {told}");
            assert!(error.starts_with(&start), "{bad}: {error}");
            let stored = place.rows(&format!("select id from {table}")).await;
            assert_eq!(stored, Vec::<Row>::new(), "{bad}");

            let skip = ImportOptions {
                on_error: OnError::SkipAndReport,
                ..options(Format::Csv)
            };
            let report = place.import(&path, "bad", skip).await.unwrap();
            let lines: Vec<_> = report.rejected.iter().map(|r| r.line).collect();
            assert_eq!((report.imported, lines), (2, vec![4]), "{bad}");
            place.run(&format!("delete from {table}")).await;
        }
    }
}

#[tokio::test]
async fn the_fields_go_to_the_columns_chosen_for_them() {
    for mut place in places("mapped").await {
        let table = format!("{}.mapped", place.schema);
        let create = format!("create table {table} (id integer, note text, more text)");
        place.run(&create).await;
        let path = place.write("remark,skipped,key\na,x,1\nb,,2\n");

        let start = sample(place.engine, &path, &Format::Csv, true, 1)
            .await
            .unwrap();
        let columns: Vec<_> = start.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(columns, ["remark", "skipped", "key"]);
        // From every row read, not only from those returned.
        assert_eq!(start.columns[2].sql_type, SqlType::Integer);
        let value = |text: &str| Some(text.to_owned());
        assert_eq!(start.rows, [[value("a"), value("x"), value("1")]]);

        let chosen = ImportOptions {
            columns: vec![value("note"), None, value("id")],
            ..options(Format::Csv)
        };
        place.import(&path, "mapped", chosen).await.unwrap();
        let stored = place
            .rows(&format!("select * from {table} order by id"))
            .await;
        assert_eq!(
            stored,
            [
                [value("1"), value("a"), None],
                [value("2"), value("b"), None]
            ]
        );
    }
}

#[tokio::test]
async fn a_cancelled_import_leaves_the_table_as_it_was() {
    for mut place in places("cancelled").await {
        let schema = place.schema.clone();
        let create = format!("create table {schema}.big (id integer)");
        place.run(&create).await;
        let lines: String = (1..=2_000).map(|n| format!("{n}\n")).collect();
        let path = place.write(&format!("id\n{lines}"));
        let table = TableId {
            schema: schema.clone(),
            table: "big".to_owned(),
        };
        let cancel = AtomicBool::new(false);
        let ended = to_table(
            &mut *place.session,
            place.engine,
            &path,
            &table,
            options(Format::Csv),
            &cancel,
            &mut |rows| cancel.store(rows > 0, Ordering::Relaxed),
        )
        .await;
        assert!(
            matches!(ended, Err(CoreError::ImportCancelled)),
            "{ended:?}"
        );
        let stored = place.rows(&format!("select id from {schema}.big")).await;
        assert_eq!(stored, Vec::<Row>::new());
    }
}

/// `name (code, day)` in `schema`, with these types.
pub(crate) fn draft(schema: &str, name: &str, types: [&str; 2]) -> TableDraft {
    let mut draft = TableDraft::new(schema);
    draft.name = name.to_owned();
    draft.add(Part::Column);
    for (column, (name, data_type)) in draft
        .columns
        .iter_mut()
        .zip([("code", types[0]), ("day", types[1])])
    {
        column.name = name.to_owned();
        column.data_type = data_type.to_owned();
    }
    draft
}

#[tokio::test]
async fn a_new_table_has_the_types_chosen_and_is_gone_when_the_import_fails() {
    for mut place in places("designed").await {
        let schema = place.schema.clone();
        let into = |types| ImportOptions {
            create: Some(NewTable::Designed(Box::new(draft(&schema, "made", types)))),
            columns: vec![Some("code".to_owned()), None, Some("day".to_owned())],
            ..options(Format::Csv)
        };
        // Its second row has too few values.
        let path = place.write("n,skipped,d\n007,x,2025-01-05\n8,x\n");
        let error = place.import(&path, "made", into(["text", "date"])).await;
        assert!(
            matches!(error, Err(CoreError::NothingImported(_))),
            "{error:?}"
        );

        let path = place.write("n,skipped,d\n007,x,2025-01-05\n");
        // That it can be created says that the failure left none.
        let report = place.import(&path, "made", into(["text", "date"])).await;
        assert_eq!(report.unwrap().imported, 1);
        // As an integer, which is what the file proposes, it would be a 7.
        let stored = place.rows(&format!("select * from {schema}.made")).await;
        let value = |text: &str| Some(text.to_owned());
        assert_eq!(stored, [[value("007"), value("2025-01-05")]]);

        let engine = place.engine;
        let refused = |error: CoreError, types| {
            let error = error.driver_error().expect("the server's").clone();
            let problem = draft(&schema, "made", types).refused(engine, &error);
            problem.map(|problem| (problem.part, problem.position, problem.field))
        };
        let types = ["text", "date"];
        let taken = place.import(&path, "made", into(types)).await.unwrap_err();
        assert_eq!(refused(taken, types), Some((None, 0, Field::Name)));
        // SQLite takes any word for a type.
        let types = ["text", "nope nope(("];
        place.run(&format!("drop table {schema}.made")).await;
        let unknown = place.import(&path, "made", into(types)).await.unwrap_err();
        let of_type = Some((Some(Part::Column), 1, Field::Type));
        assert_eq!(refused(unknown, types), of_type);
    }
}

fn million_lines(format: &Format) -> String {
    let rows = 1..=1_000_000;
    if *format == Format::Json {
        let row = |n| {
            format!(
                "{{\"id\":{n},\"note\":\"note {n:0>80}\",\"price\":{n}.50,\"born\":\"2025-01-02\"}}"
            )
        };
        return format!("[{}]", rows.map(row).collect::<Vec<_>>().join(",\n"));
    }
    let row = |n| format!("{n},\"note {n:0>80}\",{n}.50,2025-01-02\n");
    format!("id,note,price,born\n{}", rows.map(row).collect::<String>())
}

/// Run alone, in a release build, as [`peak_memory`] is the whole process's:
/// `cargo test --release -p df-core --test it -- --ignored million_lines --nocapture`.
#[tokio::test]
#[ignore = "imports a million lines"]
async fn a_million_lines_are_imported_in_bounded_memory() {
    for mut place in places("million").await {
        let create = format!(
            "create table {}.big (id integer, note text, price numeric(12,2), born date)",
            place.schema
        );
        place.run(&create).await;
        for format in [Format::Csv, Format::Json] {
            let path = place.write(&million_lines(&format));
            // What writing the file took is not the import's.
            std::fs::write("/proc/self/clear_refs", "5").unwrap();

            let (before, started) = (peak_memory(), std::time::Instant::now());
            let report = place
                .import(&path, "big", options(format.clone()))
                .await
                .unwrap();
            let (elapsed, after) = (started.elapsed(), peak_memory());
            println!(
                "{} {format:?}: 1,000,000 rows in {elapsed:.1?}; peak memory {before} -> {after} MiB",
                place.engine
            );
            assert_eq!(report.imported, 1_000_000);
            assert!(after - before < 100, "{before} -> {after} MiB");
            place
                .run(&format!("delete from {}.big", place.schema))
                .await;
        }
    }
}

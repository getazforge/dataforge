//! Files written by an export read back into a table, and files a table refuses. On SQLite
//! always, and on PostgreSQL when `DF_TEST_PG_PORT` is set.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::export::{ExportOptions, to_file};
use df_core::import::{ImportOptions, ImportReport, OnError, sample, to_table};
use df_core::transfer::TableId;
use df_core::{CoreError, CsvFormat, Format};
use df_driver_api::{Engine, ExecOutcome, Row, Session};

use crate::postgres::copy::{Source, peak_memory};
use crate::sqlite::grid::{database, session as sqlite};

/// Values a file could lose or confuse: quotes, separators, line breaks, NULL beside the
/// empty text and beside its own name.
const NOTES: &str = "(1, 'plain'), (2, null), (3, ''), (4, 'NULL'), (5, 'a,b;c|d\te'), \
     (6, 'say \"it''s\"'), (7, 'one\ntwo\r\n\nthree'), (8, ' ñ 😀 '), (9, '\\N')";

struct Place {
    session: Box<dyn Session>,
    engine: Engine,
    schema: String,
    folder: PathBuf,
    /// Drops the schema.
    _source: Option<Source>,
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
    }];
    if let Some(source) = Source::create(&format!("import_{test}")).await {
        places.push(Place {
            session: crate::postgres::copy::session().await.unwrap(),
            engine: Engine::Postgres,
            schema: source.table.schema.clone(),
            folder: database(&format!("import-{test}-pg")).0,
            _source: Some(source),
        });
    }
    places
}

impl Place {
    async fn run(&mut self, sql: &str) {
        self.session.execute(sql, 0).await.expect(sql);
    }

    async fn rows(&mut self, sql: &str) -> Vec<Row> {
        match self.session.execute(sql, 100).await.expect(sql) {
            ExecOutcome::Rows(set) => set.rows,
            ExecOutcome::Command { .. } => panic!("{sql} returned no rows"),
        }
    }

    fn write(&self, text: &str) -> PathBuf {
        let path = self.folder.join("rows.csv");
        std::fs::write(&path, text).unwrap();
        path
    }

    async fn import(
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

fn options(format: Format) -> ImportOptions {
    ImportOptions {
        format,
        header: true,
        create_table: false,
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
        let fill = format!("insert into {schema}.notes values {NOTES}");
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
        if place.engine == Engine::Postgres {
            refused.push(("x,b", "line 4, column id, invalid integer `x`"));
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

        let start = sample(&path, &Format::Csv, true, 1).await.unwrap();
        assert_eq!(start.columns, ["remark", "skipped", "key"]);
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
            &mut |_| cancel.store(true, Ordering::Relaxed),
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

/// Run alone, in a release build, as [`peak_memory`] is the whole process's:
/// `cargo test --release -p df-core --test it -- --ignored million_lines --nocapture`.
#[tokio::test]
#[ignore = "imports a million lines"]
async fn a_million_lines_are_imported_in_bounded_memory() {
    for mut place in places("million").await {
        let create = format!("create table {}.big (id integer, note text)", place.schema);
        place.run(&create).await;
        let lines: String = (1..=1_000_000)
            .map(|n| format!("{n},\"note {n:0>80}\"\n"))
            .collect();
        let path = place.write(&format!("id,note\n{lines}"));
        drop(lines);
        // What writing the file took is not the import's.
        std::fs::write("/proc/self/clear_refs", "5").unwrap();

        let (before, started) = (peak_memory(), std::time::Instant::now());
        let report = place
            .import(&path, "big", options(Format::Csv))
            .await
            .unwrap();
        let (elapsed, after) = (started.elapsed(), peak_memory());
        println!(
            "{}: 1,000,000 rows in {elapsed:.1?}; peak memory {before} -> {after} MiB",
            place.engine
        );
        assert_eq!(report.imported, 1_000_000);
        assert!(after - before < 100, "{before} -> {after} MiB");
    }
}

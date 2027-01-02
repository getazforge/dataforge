//! Importing files into a real SQL Server. They run when `DF_TEST_MSSQL_PORT` is set, with
//! the variables of the driver's tests. Each test works in its own table.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::support::{DropOnExit, catalog_turn, one, rows, run, session};
use df_core::import::{self, ImportOptions, ImportReport, NewTable, OnError};
use df_core::transfer::TableId;
use df_core::{CoreError, Field, Format, Part, TableDraft};
use df_driver_api::{Engine, Row};
use df_driver_mssql::MssqlSession;
use tokio::sync::MutexGuard;

use crate::import::skipped::skips_many;

/// `dbo.{name}` of this process, the session that imports into it and one that looks.
struct Table {
    name: String,
    session: MssqlSession,
    other: MssqlSession,
    file: PathBuf,
    _cleanup: DropOnExit,
    /// Last, so that it is released after the table is dropped.
    _turn: MutexGuard<'static, ()>,
}

impl Table {
    /// With the columns of `definition`; without one the import creates it.
    async fn new(id: &str, definition: Option<&str>) -> Option<Self> {
        let turn = catalog_turn().await;
        let mut other = session().await?;
        let name = format!("df_import_{}_{id}", std::process::id());
        let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
        if let Some(definition) = definition {
            run(&mut other, &format!("create table dbo.{name} {definition}")).await;
        }
        Some(Self {
            file: std::env::temp_dir().join(format!("{name}.csv")),
            name,
            session: session().await?,
            other,
            _cleanup: cleanup,
            _turn: turn,
        })
    }

    async fn import(
        &mut self,
        csv: &str,
        header: bool,
        create_table: bool,
        on_error: OnError,
    ) -> Result<ImportReport, CoreError> {
        let options = ImportOptions {
            format: Format::Csv,
            header,
            create: create_table.then_some(NewTable::Proposed),
            columns: Vec::new(),
            on_error,
        };
        self.import_with(csv, options).await
    }

    async fn import_with(
        &mut self,
        csv: &str,
        options: ImportOptions,
    ) -> Result<ImportReport, CoreError> {
        std::fs::write(&self.file, csv).unwrap();
        let result = import::to_table(
            &mut self.session,
            Engine::SqlServer,
            &self.file,
            &TableId {
                schema: "dbo".to_owned(),
                table: self.name.clone(),
            },
            options,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .await;
        std::fs::remove_file(&self.file).unwrap();
        // Whatever happened, no transaction is left behind.
        let open = one(&mut self.session, "select @@trancount").await;
        assert_eq!(open.as_deref(), Some("0"));
        result
    }

    async fn stored(&mut self, columns: &str) -> Vec<Row> {
        let sql = format!("select {columns} from dbo.{} order by 1", self.name);
        rows(&mut self.other, &sql).await.rows
    }
}

fn row(cells: &[Option<&str>]) -> Row {
    cells.iter().map(|c| c.map(str::to_owned)).collect()
}

fn reported(report: &ImportReport) -> Vec<(u64, Option<&str>)> {
    let rejected = report.rejected.iter();
    rejected.map(|r| (r.line, r.column.as_deref())).collect()
}

#[tokio::test]
async fn creates_a_table_with_inferred_types() {
    let Some(mut table) = Table::new("new", None).await else {
        return;
    };
    let csv = "id,big,price,on,day,[no]te\n\
         1,9999999999,2.50,t,2025-01-05,\"Ñandú, ✓ it's\"\n\
         2,1,-0.125,false,2025-02-10,\"a\\\nb\\\r\nc\"\n\
         3,,,,,\n";

    let report = table.import(csv, true, true, OnError::Abort).await.unwrap();

    assert_eq!(report.imported, 3);
    let sql = format!(
        "select concat(c.name, ' ', type_name(c.user_type_id), ' ', c.precision, ',', c.scale) \
         from sys.columns c where c.object_id = object_id(N'dbo.{}') order by c.column_id",
        table.name
    );
    let types: Vec<Row> = [
        "id int 10,0",
        "big bigint 19,0",
        "price decimal 38,10",
        "on bit 1,0",
        "day date 10,0",
        "[no]te nvarchar 0,0",
    ]
    .iter()
    .map(|t| row(&[Some(t)]))
    .collect();
    assert_eq!(rows(&mut table.other, &sql).await.rows, types);
    assert_eq!(
        table.stored("*").await,
        [
            row(&[
                Some("1"),
                Some("9999999999"),
                Some("2.5000000000"),
                Some("1"),
                Some("2025-01-05"),
                Some("Ñandú, ✓ it's")
            ]),
            row(&[
                Some("2"),
                Some("1"),
                Some("-0.1250000000"),
                Some("0"),
                Some("2025-02-10"),
                Some("a\\\nb\\\r\nc")
            ]),
            row(&[Some("3"), None, None, None, None, None]),
        ]
    );
}

#[tokio::test]
async fn fills_an_existing_table() {
    let definition = "(Id int primary key, Flag bit, note nvarchar(20))";
    let Some(mut table) = Table::new("existing", Some(definition)).await else {
        return;
    };
    // The file names the columns in its own order and case.
    let csv = "note,flag,id\nfirst,TRUE,1\nsecond,f,2\nthird,1,3\n";

    let report = table
        .import(csv, true, false, OnError::Abort)
        .await
        .unwrap();

    assert_eq!(report.imported, 3);
    assert_eq!(
        table.stored("Id, Flag, note").await,
        [
            row(&[Some("1"), Some("1"), Some("first")]),
            row(&[Some("2"), Some("0"), Some("second")]),
            row(&[Some("3"), Some("1"), Some("third")]),
        ]
    );
}

#[tokio::test]
async fn a_new_table_has_the_types_chosen_and_is_gone_when_the_import_fails() {
    let Some(mut table) = Table::new("designed", None).await else {
        return;
    };
    let name = table.name.clone();
    let draft = |types: [&str; 2]| {
        let mut draft = TableDraft::new("dbo");
        draft.name.clone_from(&name);
        draft.add(Part::Column);
        let named = ["code", "on"].into_iter().zip(types);
        for (column, (name, data_type)) in draft.columns.iter_mut().zip(named) {
            column.name = name.to_owned();
            column.data_type = data_type.to_owned();
        }
        draft
    };
    let into = |types| ImportOptions {
        format: Format::Csv,
        header: true,
        create: Some(NewTable::Designed(Box::new(draft(types)))),
        columns: vec![Some("code".to_owned()), None, Some("on".to_owned())],
        on_error: OnError::Abort,
    };
    let refused = |error: CoreError, types| {
        let error = error.driver_error().expect("the server's");
        let problem = draft(types).refused(Engine::SqlServer, error);
        problem.map(|problem| (problem.part, problem.position, problem.field))
    };

    let (good, bad) = (["nvarchar(9)", "bit"], ["nvarchar(9)", "nope"]);
    let failed = table
        .import_with("n,x,on\n007,x,t\n8,x,2\n", into(good))
        .await;
    assert!(
        matches!(failed, Err(CoreError::NothingImported(_))),
        "{failed:?}"
    );
    let csv = "n,x,on\n007,x,t\n";
    let unknown = table.import_with(csv, into(bad)).await.unwrap_err();
    let of_type = Some((Some(Part::Column), 1, Field::Type));
    assert_eq!(refused(unknown, bad), of_type);
    // That it can be created says that the failures left none.
    let report = table.import_with(csv, into(good)).await.unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(table.stored("*").await, [row(&[Some("007"), Some("1")])]);
    let taken = table.import_with(csv, into(good)).await.unwrap_err();
    assert_eq!(refused(taken, good), Some((None, 0, Field::Name)));
}

#[tokio::test]
async fn without_a_header_skips_the_columns_the_server_fills() {
    let definition = "(n int identity, flag bit, twice as n * 2, qty int, v rowversion)";
    let Some(mut table) = Table::new("headerless", Some(definition)).await else {
        return;
    };

    let report = table
        .import("t,5\nf,x\n", false, false, OnError::SkipAndReport)
        .await
        .unwrap();

    assert_eq!(reported(&report), [(2, Some("qty"))]);
    assert_eq!(
        table.stored("n, flag, qty").await,
        [row(&[Some("1"), Some("1"), Some("5")])]
    );
}

/// The first bad row converts but breaks a constraint; the second does not convert.
#[tokio::test]
async fn a_bad_row_aborts_the_import() {
    let definition = "(id int, qty int check (qty > 0))";
    let Some(mut table) = Table::new("abort", Some(definition)).await else {
        return;
    };
    for (bad, value) in [("2,-1", "-1"), ("2,many", "many")] {
        let csv = format!("id,qty\n1,1\n{bad}\n3,3\n");

        let error = table.import(&csv, true, false, OnError::Abort).await;

        let Err(CoreError::NothingImported(cause)) = error else {
            panic!("{bad}: {error:?}");
        };
        let CoreError::ImportRejected(rejection) = *cause else {
            panic!("{bad}: {cause:?}");
        };
        assert_eq!(rejection.line, 3, "{rejection}");
        assert_eq!(rejection.column.as_deref(), Some("qty"), "{rejection}");
        assert_eq!(rejection.value.as_deref(), Some(value), "{rejection}");
        assert_eq!(table.stored("id").await, Vec::<Row>::new(), "{bad}");
    }
}

#[tokio::test]
async fn skips_and_reports_bad_rows() {
    let definition = "(id int primary key, qty decimal(5,2) not null check (qty > 0), \
         day date, flag bit, code nvarchar(3))";
    let Some(mut table) = Table::new("skip", Some(definition)).await else {
        return;
    };
    let csv = "id,qty,day,flag,code\n\
         1,1,2025-01-05,t,ok\n\
         x,1,,,\n\
         3,1,2025-02-30,,\n\
         4,12345,,,\n\
         5,1,,2,\n\
         6,1,,,toolong\n\
         7,,,,\n\
         8,-1,,,\n\
         1,1,,,\n\
         10,1\n\
         11,1,,f,ok\n";

    let report = table
        .import(csv, true, false, OnError::SkipAndReport)
        .await
        .unwrap();

    assert_eq!(report.imported, 2);
    assert_eq!(
        reported(&report),
        [
            (3, Some("id")),
            (4, Some("day")),
            (5, Some("qty")),
            (6, Some("flag")),
            (7, Some("code")),
            (8, Some("qty")),
            (9, Some("qty")),
            // A duplicate key and a short row: the message names no column.
            (10, None),
            (11, None),
        ]
    );
    assert_eq!(
        report.rejected[0].to_string(),
        "line 3, column id, invalid int `x`"
    );
    assert_eq!(
        table.stored("id").await,
        [row(&[Some("1")]), row(&[Some("11")])]
    );
}

#[tokio::test]
async fn refused_rows_are_counted_past_those_kept() {
    let Some(mut table) = Table::new("many", Some("(id int primary key)")).await else {
        return;
    };
    skips_many(async |csv| table.import(csv, true, false, OnError::SkipAndReport).await).await;
    assert_eq!(table.stored("count(*)").await, [row(&[Some("600")])]);
}

/// A trigger that rolls back takes the rows stored before it with it.
#[tokio::test]
async fn stops_when_the_server_rolls_the_import_back() {
    let Some(mut table) = Table::new("trigger", Some("(id int)")).await else {
        return;
    };
    let trigger = format!(
        "create trigger dbo.{0}_t on dbo.{0} after insert as \
         if exists (select 1 from inserted where id = 2) rollback",
        table.name
    );
    run(&mut table.other, &trigger).await;

    for on_error in [OnError::Abort, OnError::SkipAndReport] {
        let result = table.import("id\n1\n2\n3\n", true, false, on_error).await;

        let Err(CoreError::NothingImported(cause)) = result else {
            panic!("{on_error:?}: {result:?}");
        };
        assert!(
            matches!(*cause, CoreError::RolledBackByServer(_)),
            "{on_error:?}: {cause:?}"
        );
        assert_eq!(table.stored("id").await, Vec::<Row>::new());
    }
}

#[tokio::test]
async fn a_value_the_column_would_change_is_refused() {
    let definition = "(id int, price decimal(5,2), code varchar(3), born date, at datetime2(0), \
         zoned datetimeoffset(0), starts time(0))";
    let Some(mut table) = Table::new("exact", Some(definition)).await else {
        return;
    };
    let refused = [
        ("price", "1.005", "decimal(5,2)"),
        ("code", "abcd", "varchar(3)"),
        ("born", "2024-01-01 10:00", "date"),
        ("at", "2024-01-01 10:00:00.6", "datetime2(0)"),
        ("at", "2024-01-01 10:00:00 +02:00", "datetime2(0)"),
        ("starts", "10:00:00+02:00", "time(0)"),
        ("starts", "10:00 Z", "time(0)"),
    ];
    for (column, value, type_name) in refused {
        let csv = format!("id,{column}\n1,\n2,{value}\n3,\n");
        let told = format!("line 3, column {column}, invalid {type_name} `{value}`");

        let stopped = table.import(&csv, true, false, OnError::Abort).await;
        let stopped = stopped.expect_err(value).to_string();
        assert_eq!(stopped, format!("no row was imported: {told}"));
        assert_eq!(table.stored("id").await, Vec::<Row>::new(), "{value}");

        let report = table
            .import(&csv, true, false, OnError::SkipAndReport)
            .await
            .unwrap();
        let rejected: Vec<_> = report.rejected.iter().map(ToString::to_string).collect();
        assert_eq!((report.imported, rejected), (2, vec![told]));
        run(&mut table.other, &format!("delete from dbo.{}", table.name)).await;
    }

    // Without a header the columns are those of the table, in its order.
    let csv = "1,1.5,abc,2024-01-01,2024-01-01 10:00:00,2024-01-01 10:00:00 +02:00,10:00:00\n";
    let report = table.import(csv, false, false, OnError::Abort).await;
    assert_eq!(report.unwrap().imported, 1);
    let stored = [
        "1",
        "1.50",
        "abc",
        "2024-01-01",
        "2024-01-01 10:00:00",
        "2024-01-01 10:00:00 +02:00",
        "10:00:00",
    ];
    assert_eq!(table.stored("*").await, [row(&stored.map(Some))]);
}

#[tokio::test]
async fn an_alias_type_refuses_what_its_base_would_change() {
    let Some(mut table) = Table::new("alias", None).await else {
        return;
    };
    let name = table.name.clone();
    let (price, code) = (format!("{name}_price"), format!("{name}_code"));
    let starts = format!("{name}_starts");
    // One guard for all, so that the types go after the table that uses them.
    table._cleanup = DropOnExit::new([
        format!("table dbo.{name}"),
        format!("type dbo.{price}"),
        format!("type dbo.{code}"),
        format!("type dbo.{starts}"),
    ]);
    for sql in [
        format!("create type dbo.{price} from decimal(5,2)"),
        format!("create type dbo.{code} from nvarchar(3)"),
        format!("create type dbo.{starts} from time(0)"),
        format!(
            "create table dbo.{name} (id int, price dbo.{price}, code dbo.{code}, \
             starts dbo.{starts})"
        ),
    ] {
        run(&mut table.other, &sql).await;
    }

    // The columns named by a header, then those of the table in its order.
    for header in [true, false] {
        let named = if header { "id,price,code,starts\n" } else { "" };
        let csv =
            format!("{named}1,1.23,abc,10:00\n2,1.234,,\n3,12345.6,,\n4,,abcd,\n5,,,10:00Z\n");
        let report = table
            .import(&csv, header, false, OnError::SkipAndReport)
            .await
            .unwrap();
        let first = 1 + u64::from(header);
        let rejected: Vec<_> = report.rejected.iter().map(ToString::to_string).collect();
        let told = [
            (1, "price, invalid decimal(5,2) `1.234`"),
            (2, "price, invalid decimal(5,2) `12345.6`"),
            (3, "code, invalid nvarchar(3) `abcd`"),
            (4, "starts, invalid time(0) `10:00Z`"),
        ]
        .map(|(after, what)| format!("line {}, column {what}", first + after));
        assert_eq!((report.imported, rejected), (1, told.to_vec()));
        assert_eq!(
            table.stored("*").await,
            [row(&[
                Some("1"),
                Some("1.23"),
                Some("abc"),
                Some("10:00:00")
            ])]
        );
        run(&mut table.other, &format!("delete from dbo.{}", table.name)).await;
    }
}

//! Driver tests against a real server. They run when `DF_TEST_MSSQL_PORT` is set
//! (locally the `dfaudit-mssql` container) and are skipped otherwise. They create
//! temporary tables where they can; other objects carry the process id and are dropped.
//!
//! Variables: `DF_TEST_MSSQL_HOST` (127.0.0.1), `DF_TEST_MSSQL_PORT`,
//! `DF_TEST_MSSQL_USER` (sa), `DF_TEST_MSSQL_PASSWORD`, `DF_TEST_MSSQL_DB` (shop).

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use df_driver_api::{ErrorKind, ExecOutcome, Param, Session, SslMode};
use df_driver_mssql::connect;
use support::{one, rows, run, session, test_server};

fn texts(row: &[Option<String>]) -> Vec<Option<&str>> {
    row.iter().map(Option::as_deref).collect()
}

fn text(value: &str) -> Option<Param> {
    Some(Param::Text(value.to_owned()))
}

#[tokio::test]
async fn connects_and_reports_the_server() {
    let Some(mut s) = session().await else { return };
    let info = s.server_info().await.unwrap();
    assert_eq!(info.product, "SQL Server");
    assert!(info.version.starts_with("16."), "{}", info.version);
    assert_eq!(
        s.take_sent(),
        ["select cast(serverproperty('ProductVersion') as nvarchar(128))"]
    );
}

#[tokio::test]
async fn the_ssl_mode_decides_what_is_encrypted() {
    let Some((config, password)) = test_server() else {
        return;
    };
    let sql = "select encrypt_option from sys.dm_exec_connections where session_id = @@spid";
    for (ssl_mode, encrypted) in [(SslMode::Disable, "FALSE"), (SslMode::Require, "TRUE")] {
        let config = df_driver_api::ConnectionConfig {
            ssl_mode,
            ..config.clone()
        };
        let mut s = connect(&config, Some(&password)).await.unwrap();
        assert_eq!(one(&mut s, sql).await.as_deref(), Some(encrypted));
    }
}

#[tokio::test]
async fn a_wrong_password_is_a_connection_error_with_the_servers_code() {
    let Some((config, _)) = test_server() else {
        return;
    };
    let err = connect(&config, Some("not-the-password"))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connection, "{err}");
    assert_eq!(err.code.as_deref(), Some("18456"), "{err}");
}

#[tokio::test]
async fn decodes_each_type() {
    let Some(mut s) = session().await else { return };
    run(
        &mut s,
        "create table #types (ti tinyint, si smallint, i int, bi bigint, d decimal(14,2), \
         nu numeric(38,0), f float, r real, m money, b bit, c char(3), v varchar(10), \
         nv nvarchar(10), nc nchar(2), tx text, nt ntext, vm nvarchar(max), day date, \
         tm time(7), dt datetime, sdt smalldatetime, dt2 datetime2(3), \
         dto datetimeoffset(7), u uniqueidentifier, bin binary(3), vb varbinary(10), x xml)",
    )
    .await;
    let inserted = run(
        &mut s,
        "insert into #types values (255, -32768, -2147483648, 9223372036854775807, \
         -10849.60, 99999999999999999999999999999999999999, -0.25, 1.5, -12.3456, 1, \
         'ab', 'año', N'日本 €', N'ñ', 'long', N'largo ✓', replicate(cast(N'x' as \
         nvarchar(max)), 5000), '2025-01-02', '23:59:59.1234567', \
         '2025-01-02 03:04:05.007', '2025-01-02 03:04:00', '2025-01-02 03:04:05.060', \
         '2025-01-02 01:30:00.5 +05:30', '6F9619FF-8B86-D011-B42D-00C04FC964FF', \
         0xDEAD, 0x00FF, N'<a>1</a>')",
    )
    .await;
    assert_eq!(inserted, ExecOutcome::Command { rows_affected: 1 });
    run(&mut s, "insert into #types (ti) values (null)").await;

    let result = rows(&mut s, "select * from #types order by ti desc").await;

    let long = "x".repeat(5000);
    assert_eq!(
        texts(&result.rows[0]),
        [
            Some("255"),
            Some("-32768"),
            Some("-2147483648"),
            Some("9223372036854775807"),
            Some("-10849.60"),
            Some("99999999999999999999999999999999999999"),
            Some("-0.25"),
            Some("1.5"),
            Some("-12.3456"),
            Some("1"),
            Some("ab "),
            Some("año"),
            Some("日本 €"),
            Some("ñ "),
            Some("long"),
            Some("largo ✓"),
            Some(long.as_str()),
            Some("2025-01-02"),
            Some("23:59:59.1234567"),
            Some("2025-01-02 03:04:05.007"),
            Some("2025-01-02 03:04:00"),
            Some("2025-01-02 03:04:05.060"),
            Some("2025-01-02 01:30:00.5000000 +05:30"),
            Some("6F9619FF-8B86-D011-B42D-00C04FC964FF"),
            Some("0xDEAD00"),
            Some("0x00FF"),
            Some("<a>1</a>"),
        ]
    );
    assert_eq!(result.rows[1], vec![None; 27]);
    let names = [
        "tinyint",
        "smallint",
        "int",
        "bigint",
        "decimal",
        "numeric",
        "float",
        "real",
        "money",
        "bit",
        "char",
        "varchar",
        "nvarchar",
        "nchar",
        "text",
        "ntext",
        "nvarchar",
        "date",
        "time",
        "datetime",
        "smalldatetime",
        "datetime2",
        "datetimeoffset",
        "uniqueidentifier",
        "binary",
        "varbinary",
        "xml",
    ];
    let types = |set: &df_driver_api::RowSet| -> Vec<String> {
        set.columns.iter().map(|c| c.type_name.clone()).collect()
    };
    assert_eq!(types(&result), names);
    // A NULL first row still tells the sizes of a family apart, except that a
    // compressed NULL `smalldatetime` reads as `datetime`.
    let nulls = rows(&mut s, "select * from #types order by ti").await;
    let mut null_names = names;
    null_names[20] = "datetime";
    assert_eq!(types(&nulls), null_names);
}

#[tokio::test]
async fn binds_text_bytes_and_null() {
    let Some(mut s) = session().await else { return };
    run(
        &mut s,
        "create table #p (id bigint, name nvarchar(40), raw varbinary(10), day date)",
    )
    .await;
    let bytes = Some(Param::Bytes(vec![0, 255]));
    let params = [
        text("9007199254740993"),
        text("x'; drop table #p; -- ?"),
        bytes.clone(),
        text("2025-01-02"),
    ];
    let inserted = s
        .execute_with_params("insert into #p values (?, ?, ?, ?)", &params, 0)
        .await
        .unwrap();
    assert_eq!(inserted, ExecOutcome::Command { rows_affected: 1 });
    let nulls = s
        .execute_with_params(
            "insert into #p values (?, ?, ?, ?)",
            &[None, None, None, None],
            0,
        )
        .await
        .unwrap();
    assert_eq!(nulls, ExecOutcome::Command { rows_affected: 1 });

    let sql = "select id, name, raw, day from #p where raw = :raw or id = :id";
    let found = s
        .execute_with_params(sql, &[bytes, text("9007199254740993")], 10)
        .await
        .unwrap();
    let ExecOutcome::Rows(found) = found else {
        panic!("expected rows");
    };
    assert_eq!(
        texts(&found.rows[0]),
        [
            Some("9007199254740993"),
            Some("x'; drop table #p; -- ?"),
            Some("0x00FF"),
            Some("2025-01-02"),
        ]
    );
    let updated = s
        .execute_with_params("update #p set name = :n", &[text("y")], 0)
        .await
        .unwrap();
    assert_eq!(updated, ExecOutcome::Command { rows_affected: 2 });

    s.take_sent();
    let err = s
        .execute_with_params("delete from #p where id = ?", &[], 0)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(s.take_sent(), Vec::<String>::new());
}

#[tokio::test]
async fn a_server_error_keeps_its_number_and_the_session() {
    let Some(mut s) = session().await else { return };
    let err = s.execute("select no_such_column", 1).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Server);
    assert_eq!(err.code.as_deref(), Some("207"));
    assert!(err.message.contains("no_such_column"), "{err}");
    // Errors that arrive after rows, or after the first result.
    for sql in [
        "select 1 / 0",
        "select 1; select 1 / 0",
        "select 1; raiserror('late', 16, 1)",
    ] {
        let err = s.execute(sql, 1).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Server, "{sql}: {err}");
        assert_eq!(one(&mut s, "select 2").await.as_deref(), Some("2"));
    }
}

#[tokio::test]
async fn a_clr_type_reads_as_its_bytes() {
    let Some(mut s) = session().await else { return };
    let result = rows(&mut s, "select hierarchyid::Parse('/1/')").await;
    assert_eq!(result.columns[0].type_name, "udt");
    assert_eq!(texts(&result.rows[0]), [Some("0x58")]);
}

#[tokio::test]
async fn keeps_the_first_result_and_stops_after_max_rows() {
    let Some(mut s) = session().await else { return };
    let sql = "select n from (values (1), (2), (3)) t(n) order by n; select 'second'";
    let ExecOutcome::Rows(limited) = s.execute(sql, 2).await.unwrap() else {
        panic!("expected rows");
    };
    assert_eq!(limited.rows.len(), 2);
    assert!(limited.has_more);
    assert_eq!(limited.columns[0].name, "n");
    let empty = rows(&mut s, "select 1 as n where 1 = 0").await;
    assert_eq!(empty.columns.len(), 1);
    assert!(empty.rows.is_empty());
    // The later statements of a batch run even though their results are not kept.
    run(&mut s, "create table #later (id int)").await;
    run(&mut s, "select 1; insert into #later values (1)").await;
    assert_eq!(
        one(&mut s, "select count(*) from #later").await.as_deref(),
        Some("1")
    );
}

//! Copying a table on a real server. Runs when `DF_TEST_PG_PORT` is set; see
//! `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use std::sync::atomic::{AtomicBool, Ordering};

use df_core::CoreError;
use df_core::compare::data::{Change, compare_tables};
use df_core::transfer::{CopyMode, CopyPlan, TableId, copy_table};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session, SslMode};

use crate::copy::same_names;

fn server(port_variable: &str, ssl_mode: SslMode) -> Option<(ConnectionConfig, String)> {
    let Ok(port) = std::env::var(port_variable) else {
        eprintln!("{port_variable} is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode,
        properties: Default::default(),
        trusted_certificate: None,
    };
    Some((config, var("DF_TEST_PG_PASSWORD", "postgres")))
}

async fn connect(port_variable: &str, ssl_mode: SslMode) -> Option<Box<dyn Session>> {
    let (config, password) = server(port_variable, ssl_mode)?;
    let session = df_driver_postgres::connect(&config, Some(&password)).await;
    Some(Box::new(session.expect("connects")))
}

/// Another session on the server of [`Source`].
pub(crate) async fn session() -> Option<Box<dyn Session>> {
    connect("DF_TEST_PG_PORT", SslMode::Disable).await
}

async fn run(session: &mut dyn Session, sql: &str) {
    session.execute(sql, 0).await.expect(sql);
}

async fn count(session: &mut dyn Session, table: &str) -> String {
    let sql = format!("select count(*) from {table}");
    match session.execute(&sql, 1).await.expect("counts") {
        ExecOutcome::Rows(set) => set.rows[0][0].clone().expect("a number"),
        other => panic!("{other:?}"),
    }
}

/// Three rows of the values a copy could lose, in a schema that is dropped with it.
pub(crate) struct Source {
    pub(crate) session: Box<dyn Session>,
    pub(crate) table: TableId,
}

impl Source {
    pub(crate) const COLUMNS: &[&str] = &[
        "id", "name", "note", "ok", "price", "ratio", "single", "born", "at", "instant", "raw",
        "doc",
    ];

    pub(crate) async fn create(id: &str) -> Option<Self> {
        let mut session = connect("DF_TEST_PG_PORT", SslMode::Disable).await?;
        let schema = format!("df_it_copy_{id}_{}", std::process::id());
        for sql in [
            format!("drop schema if exists {schema} cascade"),
            format!("create schema {schema}"),
            format!(
                "create table {schema}.t (id integer primary key, name varchar(40) not null, \
                 note text, ok boolean, price numeric(12,2), ratio double precision, \
                 single real, born date, at timestamp, instant timestamptz, raw bytea, \
                 doc jsonb)"
            ),
            format!(
                "insert into {schema}.t values \
                 (1, 'it''s a|b', E'back\\\\slash \\\\ and\\nnew line ñ 😀', true, 10.50, 0.1, \
                  0.25, '2025-01-02', '2025-01-02 03:04:05.123456', '2025-01-02 03:04:05+00', \
                  '\\x00ff10', '{{\"a\": 1}}'), \
                 (2, '', '', false, -0.01, -2.5, -1.5, '1999-12-31', '1999-12-31 23:59:59', \
                  '1999-12-31 23:59:59.5+00', '\\x', '[]'), \
                 (3, 'null', null, null, null, null, null, null, null, null, null, null)"
            ),
        ] {
            run(&mut *session, &sql).await;
        }
        let table = TableId {
            schema,
            table: "t".to_owned(),
        };
        Some(Self { session, table })
    }
}

impl Drop for Source {
    /// On its own thread and runtime: `drop` cannot await the test's.
    fn drop(&mut self) {
        let sql = format!("drop schema if exists {} cascade", self.table.schema);
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime.block_on(async {
                if let Some(mut session) = connect("DF_TEST_PG_PORT", SslMode::Disable).await {
                    run(&mut *session, &sql).await;
                }
            });
        });
        // A second panic while unwinding would abort the test run.
        if cleanup.join().is_err() && !std::thread::panicking() {
            panic!("the test's schema was not dropped");
        }
    }
}

#[tokio::test]
async fn appends_replaces_and_cancels_with_an_exact_count_and_keeps_what_it_must() {
    let Some(mut source) = Source::create("modes").await else {
        return;
    };
    let mut target = connect("DF_TEST_PG_PORT", SslMode::Disable)
        .await
        .expect("set");
    let schema = source.table.schema.clone();
    let big = format!("{schema}.big");
    for sql in [
        format!("create table {big} as select n as id from generate_series(1, 2000) n"),
        format!("create table {schema}.kept (id integer)"),
        format!("insert into {schema}.kept values (-1)"),
    ] {
        run(&mut *source.session, &sql).await;
    }
    let kept = format!("{schema}.kept");
    let plan = |mode| CopyPlan {
        source: TableId {
            schema: schema.clone(),
            table: "big".to_owned(),
        },
        target: TableId {
            schema: schema.clone(),
            table: "kept".to_owned(),
        },
        same_database: true,
        columns: same_names(&["id"]),
        mode,
    };
    let replace = CopyMode::Replace {
        confirmed: kept.clone(),
    };
    let cancel = AtomicBool::new(false);
    let pg = Engine::Postgres;

    // Cancelled with rows already sent: the old row is still the only one.
    let cancelled = copy_table(
        (&mut *source.session, pg),
        (&mut *target, pg),
        &plan(replace.clone()),
        &cancel,
        &mut |_| cancel.store(true, Ordering::Relaxed),
    )
    .await;
    assert!(matches!(cancelled, Err(CoreError::CopyCancelled)));
    assert_eq!(count(&mut *target, &kept).await, "1");

    cancel.store(false, Ordering::Relaxed);
    for (mode, rows) in [(CopyMode::Append, "2001"), (replace, "2000")] {
        let copied = copy_table(
            (&mut *source.session, pg),
            (&mut *target, pg),
            &plan(mode),
            &cancel,
            &mut |_| {},
        )
        .await
        .expect("copies");
        assert_eq!(copied, 2000);
        assert_eq!(count(&mut *target, &kept).await, rows);
    }

    // A table that is there is never made again.
    let exists = copy_table(
        (&mut *source.session, pg),
        (&mut *target, pg),
        &plan(CopyMode::Create),
        &cancel,
        &mut |_| {},
    )
    .await;
    assert!(matches!(exists, Err(CoreError::Driver(_))), "{exists:?}");
    assert_eq!(count(&mut *target, &kept).await, "2000");

    run(&mut *target, &format!("delete from {kept} where id = 7")).await;
    run(&mut *target, &format!("insert into {kept} values (0)")).await;
    let diff = compare_tables(
        (&mut *source.session, pg, &plan(CopyMode::Append).source),
        (&mut *target, pg, &plan(CopyMode::Append).target),
        &["id".to_owned()],
        &cancel,
    )
    .await
    .expect("compares");
    assert_eq!(
        (diff.added, diff.removed, diff.changed, diff.unchanged),
        (1, 1, 0, 1999)
    );
    let shown: Vec<_> = diff.rows.iter().map(|r| r.change).collect();
    assert_eq!(shown, [Change::Removed, Change::Added]);
}

/// The most memory this process has held, in MiB.
pub(crate) fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find(|line| line.starts_with("VmHWM:"));
    let kib = line.and_then(|line| line.split_whitespace().nth(1));
    kib.and_then(|kib| kib.parse::<u64>().ok()).expect("a size") / 1024
}

/// GRD-019's acceptance: a million rows between two servers in bounded memory. Run alone,
/// in a release build, with `DF_TEST_PG_B_PORT` naming the second server (over TLS):
/// `cargo test --release -p df-core --test it -- --ignored million`.
#[tokio::test]
#[ignore = "copies a million rows between two servers"]
async fn a_million_rows_reach_another_server_in_bounded_memory() {
    let (Some(mut source), Some(mut target)) = (
        connect("DF_TEST_PG_PORT", SslMode::Disable).await,
        connect("DF_TEST_PG_B_PORT", SslMode::Require).await,
    ) else {
        return;
    };
    let schema = format!("df_it_million_{}", std::process::id());
    for session in [&mut source, &mut target] {
        run(&mut **session, &format!("create schema {schema}")).await;
    }
    let sql = format!(
        "create table {schema}.t as select n as id, md5(n::text) as hash, \
         now() as at, n % 2 = 0 as even from generate_series(1, 1000000) n"
    );
    run(&mut *source, &sql).await;
    let id = TableId {
        schema: schema.clone(),
        table: "t".to_owned(),
    };
    let plan = CopyPlan {
        source: id.clone(),
        target: id,
        same_database: false,
        columns: same_names(&["id", "hash", "at", "even"]),
        mode: CopyMode::Create,
    };

    let (before, started) = (peak_memory(), std::time::Instant::now());
    let copied = copy_table(
        (&mut *source, Engine::Postgres),
        (&mut *target, Engine::Postgres),
        &plan,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .await;
    let (elapsed, after) = (started.elapsed(), peak_memory());
    let stored = count(&mut *target, &format!("{schema}.t")).await;
    for session in [&mut source, &mut target] {
        run(&mut **session, &format!("drop schema {schema} cascade")).await;
    }

    println!("1,000,000 rows in {elapsed:.1?}; peak memory {before} -> {after} MiB");
    assert_eq!(copied.expect("copies"), 1_000_000);
    assert_eq!(stored, "1000000");
    assert!(after - before < 100, "{before} -> {after} MiB");
}

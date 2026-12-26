//! A view's definition, read from a real server. They run when `DF_TEST_MYSQL_PORT` is
//! set, with the variables of the driver's tests. Each test works in its own objects.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

mod support;

use df_driver_api::{ErrorKind, ExecOutcome, Session, ViewDefinition};
use df_driver_mysql::MySqlSession;
use support::{DropOnExit, run, session, var};

/// The names of one test's table and views, and the guard that drops them.
fn names(id: &str) -> ([String; 3], DropOnExit) {
    let table = format!("df_it_{id}_{}", std::process::id());
    let names = [table.clone(), format!("{table} a`b"), format!("{table}_2")];
    let cleanup = DropOnExit::new([
        format!("view {}", quoted(&names[2])),
        format!("view {}", quoted(&names[1])),
        format!("table {table}"),
    ]);
    (names, cleanup)
}

fn quoted(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

async fn read(session: &mut MySqlSession, view: &str) -> ViewDefinition {
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let found = session.describe_view(&database, view).await.unwrap();
    found.unwrap()
}

async fn current_database(session: &mut MySqlSession) -> Option<String> {
    let ExecOutcome::Rows(set) = run(session, "select database()").await else {
        panic!("no rows");
    };
    set.rows[0][0].clone()
}

#[tokio::test]
async fn reads_a_view_and_a_view_of_it() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([table, first, second], _cleanup) = names("view");
    run(&mut s, &format!("create table {table} (id int, n int)")).await;
    run(
        &mut s,
        &format!(
            "create algorithm = merge sql security invoker view {} as \
             select id, n from {table} where n > 0 with local check option",
            quoted(&first)
        ),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create algorithm = temptable view {second} (`key`, `text`) as \
             select id, _latin1'é' from {} where exists (select 1 from {table})",
            quoted(&first)
        ),
    )
    .await;
    let from = |name: &str| format!("`{database}`.{}", quoted(name));

    let view = read(&mut s, &first).await;
    assert_eq!(
        view.options,
        [
            "algorithm=MERGE",
            "sql_security=INVOKER",
            "check_option=LOCAL"
        ]
    );
    assert_eq!(view.reads, [(database.clone(), table.clone())]);
    assert!(view.source.ends_with(&format!(
        "from {} where ({}.`n` > 0)",
        from(&table),
        from(&table)
    )));
    assert!(!view.materialized);
    assert_eq!(view.comment, None);

    let over = read(&mut s, &second).await;
    assert_eq!(
        over.options,
        [
            "algorithm=TEMPTABLE",
            "sql_security=DEFINER",
            "column_list=(`key`,`text`)"
        ]
    );
    assert_eq!(
        over.reads,
        [
            (database.clone(), table.clone()),
            (database.clone(), first.clone())
        ]
    );
    assert!(over.source.contains(&from(&first)), "{}", over.source);
    assert!(over.source.contains("_latin1'é'"), "{}", over.source);
    // Reading leaves the session where it was.
    assert_eq!(current_database(&mut s).await, Some(database));
}

#[tokio::test]
async fn there_is_no_view_of_a_table_or_of_nothing() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([table, _, missing], _cleanup) = names("view_none");
    run(&mut s, &format!("create table {table} (id int)")).await;
    for name in [table, missing] {
        assert_eq!(s.describe_view(&database, &name).await.unwrap(), None);
    }
}

#[tokio::test]
async fn refuses_a_view_of_a_table_that_is_gone() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([table, view, _], _cleanup) = names("view_broken");
    run(&mut s, &format!("create table {table} (id int)")).await;
    let view_sql = format!("create view {} as select id from {table}", quoted(&view));
    run(&mut s, &view_sql).await;
    run(&mut s, &format!("drop table {table}")).await;

    let refused = s.describe_view(&database, &view).await;

    let kind = refused.as_ref().err().map(|error| error.kind);
    assert_eq!(kind, Some(ErrorKind::Unsupported), "{refused:?}");
    assert_eq!(current_database(&mut s).await, Some(database));
}

/// Under `lock tables` the server reads no view but the locked ones, so `show create view`
/// fails after the session has moved.
#[tokio::test]
async fn a_failed_read_leaves_the_session_in_its_database() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([table, view, _], _cleanup) = names("view_locked");
    run(&mut s, &format!("create table {table} (id int)")).await;
    let view_sql = format!("create view {} as select id from {table}", quoted(&view));
    run(&mut s, &view_sql).await;
    run(&mut s, &format!("lock tables {table} read")).await;
    s.take_sent();

    let failed = s.describe_view(&database, &view).await;
    let sent = s.take_sent();
    run(&mut s, "unlock tables").await;

    let code = failed
        .as_ref()
        .err()
        .and_then(|error| error.code.as_deref());
    assert_eq!(code, Some("1100"), "{failed:?}");
    let back = format!("use `{database}`");
    assert_eq!(sent.last(), Some(&back), "{sent:?}");
    assert_eq!(current_database(&mut s).await, Some(database));
}

#[tokio::test]
async fn keeps_the_name_of_a_system_database_the_view_reads() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([_, view, _], _cleanup) = names("view_system");
    let view_sql = format!(
        "create view {} as select table_name from information_schema.tables",
        quoted(&view)
    );
    run(&mut s, &view_sql).await;
    s.take_sent();

    let found = read(&mut s, &view).await;
    let sent = s.take_sent();

    let from = "from `information_schema`.`TABLES`";
    assert!(found.source.contains(from), "{}", found.source);
    // Nothing of the current database is read, so there is no reason to leave it.
    assert!(!sent.iter().any(|sql| sql.starts_with("use ")), "{sent:?}");
    assert_eq!(current_database(&mut s).await, Some(database));
}

/// From a database the view does not read, both of its names are kept. The test account may
/// `use` no other than its own and `information_schema`, so from its own there is nowhere
/// to go.
#[tokio::test]
async fn reads_a_view_of_both_databases_only_from_a_third() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let ([table, view, _], _cleanup) = names("view_mixed");
    run(&mut s, &format!("create table {table} (id int)")).await;
    let view_sql = format!(
        "create view {} as select id, (select count(*) from information_schema.tables) as n \
         from {table}",
        quoted(&view)
    );
    run(&mut s, &view_sql).await;
    let may_use_others = s.execute("use performance_schema", 1).await.is_ok();
    run(&mut s, &format!("use `{database}`")).await;

    let found = s.describe_view(&database, &view).await;

    if may_use_others {
        let source = found.unwrap().unwrap().source;
        let from = format!("from `{database}`.`{table}`");
        assert!(source.contains(&from), "{source}");
        assert!(source.contains("`information_schema`.`TABLES`"), "{source}");
    } else {
        let kind = found.as_ref().err().map(|error| error.kind);
        assert_eq!(kind, Some(ErrorKind::Unsupported), "{found:?}");
    }
    assert_eq!(current_database(&mut s).await, Some(database));
}

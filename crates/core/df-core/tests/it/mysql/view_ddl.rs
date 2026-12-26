//! The script of a view run on a real MySQL server creates the same view. They run when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests. Each test works
//! in objects of its own.

use super::support::{DropOnExit, run, var};
use super::table::table;
use super::turn::shared_turn;
use df_core::{CoreError, view_ddl};
use df_driver_api::{Engine, ErrorKind, ExecOutcome, Session, ViewDefinition};
use df_driver_mysql::MySqlSession;

fn database() -> String {
    var("DF_TEST_MYSQL_DB", "shop")
}

async fn ddl(session: &mut MySqlSession, view: &str) -> Result<String, CoreError> {
    view_ddl(Engine::MySql, session, &database(), view).await
}

async fn definition(session: &mut MySqlSession, view: &str) -> ViewDefinition {
    let found = session.describe_view(&database(), view).await.unwrap();
    found.unwrap()
}

/// `show create view` without its definer.
async fn created_as(session: &mut MySqlSession, view: &str) -> String {
    let sql = format!("show create view {view}");
    let ExecOutcome::Rows(set) = run(session, &sql).await else {
        panic!("`{sql}` returned no rows");
    };
    let created = set.rows[0][1].clone().unwrap();
    let (before, rest) = created.split_once(" DEFINER=").unwrap();
    let (_, after) = rest.split_once(" SQL SECURITY ").unwrap();
    format!("{before} SQL SECURITY {after}")
}

/// A table of `columns`, two views over it, the second reading the first, and the guards,
/// which drop the views before the table.
async fn two_views(
    id: &str,
    second_clauses: &str,
) -> Option<([String; 3], [DropOnExit; 2], MySqlSession)> {
    let columns = "(id int primary key, n int, label varchar(20))";
    let (table, table_cleanup, mut other) = table(id, columns).await?;
    let (first, second) = (format!("{table}_a"), format!("{table}_b"));
    let cleanup = DropOnExit::new([format!("view {second}"), format!("view {first}")]);
    run(
        &mut other,
        &format!(
            "create algorithm = merge sql security invoker view {first} as \
             select id, n, label from {table} where n > 0 with local check option"
        ),
    )
    .await;
    run(
        &mut other,
        &format!(
            "create {second_clauses} view {second} (`Key`, `two words`) as \
             select id, concat(label, _latin1'é', _binary'x', 'é€😀 it''s \\\\') from {first} \
             where exists (select 1 from {table} where label <> ':name?')"
        ),
    )
    .await;
    Some(([table, first, second], [cleanup, table_cleanup], other))
}

#[tokio::test]
async fn the_script_creates_a_dropped_view_again() {
    let _turn = shared_turn().await;
    let clauses = [
        ("vddl_temp", "algorithm = temptable"),
        ("vddl_plain", "sql security definer"),
    ];
    for (id, second_clauses) in clauses {
        let Some(([_, first, second], _cleanup, mut other)) = two_views(id, second_clauses).await
        else {
            return;
        };
        for view in [second, first] {
            let before = definition(&mut other, &view).await;
            let created = created_as(&mut other, &view).await;
            let script = ddl(&mut other, &view).await.unwrap();

            run(&mut other, &format!("drop view {view}")).await;
            run(&mut other, script.strip_suffix(";\n").unwrap()).await;

            assert_eq!(definition(&mut other, &view).await, before, "{script}");
            assert_eq!(created_as(&mut other, &view).await, created, "{script}");
        }
    }
}

#[tokio::test]
async fn refuses_what_it_cannot_script() {
    let _turn = shared_turn().await;
    let Some(([table, first, _], _cleanup, mut other)) = two_views("vddl_refused", "").await else {
        return;
    };
    for missing in [table.as_str(), "df_it_nothing"] {
        let refused = ddl(&mut other, missing).await;
        assert!(
            matches!(refused, Err(CoreError::ObjectNotFound(_))),
            "{refused:?}"
        );
    }
    run(&mut other, &format!("drop table {table}")).await;
    let refused = ddl(&mut other, &first).await;
    let kind = match &refused {
        Err(CoreError::Driver(error)) => Some(error.kind),
        _ => None,
    };
    assert_eq!(kind, Some(ErrorKind::Unsupported), "{refused:?}");
}

#[tokio::test]
async fn the_script_keeps_the_name_of_a_system_database() {
    let _turn = shared_turn().await;
    let Some(([_, first, _], _cleanup, mut other)) = two_views("vddl_system", "").await else {
        return;
    };
    let replaced = format!(
        "create or replace view {first} as select table_name from information_schema.tables \
         where table_name = '{first}'"
    );
    run(&mut other, &replaced).await;
    let before = definition(&mut other, &first).await;
    let script = ddl(&mut other, &first).await.unwrap();

    run(&mut other, &format!("drop view {first}")).await;
    run(&mut other, script.strip_suffix(";\n").unwrap()).await;

    assert!(script.contains("`information_schema`.`TABLES`"), "{script}");
    assert_eq!(definition(&mut other, &first).await, before, "{script}");
}

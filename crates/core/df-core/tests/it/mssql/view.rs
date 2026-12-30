//! The script of a view run on a real SQL Server creates the same view. They run when
//! `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests. Each test works
//! in objects of its own.

use super::support::{DropOnExit, catalog_turn, one, run, session};
use df_core::documentation::definition;
use df_core::{ObjectKind, view_ddl};
use df_driver_api::{Engine, Session, ViewDefinition};
use df_driver_mssql::MssqlSession;

async fn describe(session: &mut MssqlSession, view: &str) -> ViewDefinition {
    let found = session.describe_view("dbo", view).await.unwrap();
    found.unwrap()
}

/// What the server itself says of the view's clauses and columns.
async fn catalog(session: &mut MssqlSession, view: &str) -> Option<String> {
    let sql = format!(
        "select concat(v.with_check_option, v.has_opaque_metadata, m.is_schema_bound, ' ', \
           (select string_agg(c.name, '|') within group (order by c.column_id) \
            from sys.columns c where c.object_id = v.object_id)) \
         from sys.views v join sys.sql_modules m on m.object_id = v.object_id \
         where v.object_id = object_id(N'dbo.{view}')"
    );
    one(session, &sql).await
}

#[tokio::test]
async fn the_script_creates_a_dropped_view_again() {
    let _turn = catalog_turn().await;
    let Some(mut s) = session().await else { return };
    let table = format!("df_view_ddl_{}", std::process::id());
    let view = format!("{table}_v");
    let _cleanup = DropOnExit::new([format!("view dbo.{view}"), format!("table dbo.{table}")]);
    run(&mut s, &format!("create table dbo.{table} (a int, b int)")).await;
    // The clauses before and after the query, and what the server says of the view.
    let cases = [
        ("", "", "000 a|b"),
        (" ( x,[y = ]] z] /* ) */ )", ";", "000 x|y = ] z"),
        (" with schemabinding", "", "001 a|b"),
        (" with view_metadata", "", "010 a|b"),
        ("", " with check option", "100 a|b"),
        ("", " -- a note;", "000 a|b"),
        (
            " (x, [y z]) with schemabinding, view_metadata",
            " -- a note\nwith check option;",
            "111 x|y z",
        ),
    ];
    for (before, after, expected) in cases {
        let create =
            format!("create view dbo.{view}{before} as select a, b from dbo.{table} where a > 0");
        run(&mut s, &format!("{create}{after}")).await;
        let described = describe(&mut s, &view).await;
        assert_eq!(catalog(&mut s, &view).await.as_deref(), Some(expected));
        let script = view_ddl(Engine::SqlServer, &mut s, "dbo", &view)
            .await
            .unwrap();

        run(&mut s, &format!("drop view dbo.{view}")).await;
        run(&mut s, &script).await;

        assert_eq!(describe(&mut s, &view).await, described, "{script}");
        let created = catalog(&mut s, &view).await;
        assert_eq!(created.as_deref(), Some(expected), "{script}");
        run(&mut s, &format!("drop view dbo.{view}")).await;
    }
}

#[tokio::test]
async fn quick_documentation_shows_the_script_of_a_view() {
    let _turn = catalog_turn().await;
    let Some(mut s) = session().await else { return };
    let view = format!("df_view_doc_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("view dbo.{view}")]);
    run(
        &mut s,
        &format!("create view dbo.{view} (x) as select 1 -- one"),
    )
    .await;

    let (engine, kind) = (Engine::SqlServer, ObjectKind::View);
    let shown = definition(engine, &mut s, "dbo", &kind, &view, None).await;

    assert_eq!(
        shown.unwrap(),
        format!("create view [dbo].[{view}] (x) as\nselect 1 -- one\n;\n")
    );
}

//! `describe_view` against a real server. Each test creates what it reads, named after its
//! process, and drops it.

use crate::support::{DropOnExit, catalog_turn, one, run, session};
use df_driver_api::{ErrorKind, Session, ViewDefinition};
use df_driver_mssql::MssqlSession;

fn name(suffix: &str) -> String {
    format!("df_view_{}_{suffix}", std::process::id())
}

async fn describe(session: &mut MssqlSession, view: &str) -> ViewDefinition {
    session
        .describe_view("dbo", view)
        .await
        .expect("reads")
        .expect("the view exists")
}

fn dbo(names: &[&String]) -> Vec<(String, String)> {
    names
        .iter()
        .map(|name| ("dbo".to_owned(), (*name).clone()))
        .collect()
}

#[tokio::test]
async fn reads_a_plain_view_and_one_that_reads_it() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (table, plain, outer) = (name("t"), name("plain"), name("outer"));
    let _cleanup = DropOnExit::new([
        format!("view dbo.{outer}"),
        format!("view dbo.{plain}"),
        format!("table dbo.{table}"),
    ]);
    run(&mut s, &format!("create table dbo.{table} (a int, b int)")).await;
    let source = format!("select a, b from {table} where a > 0");
    run(&mut s, &format!("create view dbo.{plain} as\n{source};\n")).await;
    // The table is named only with its database, and another one is elsewhere.
    let database = one(&mut s, "select db_name()").await.expect("a database");
    let outer_source = format!(
        "select p.a from dbo.{plain} p join [{database}].dbo.{table} t on t.a = p.a \
         where exists (select 1 from master.dbo.spt_values)"
    );
    run(
        &mut s,
        &format!("create view dbo.{outer} as {outer_source}"),
    )
    .await;

    assert_eq!(
        describe(&mut s, &plain).await,
        ViewDefinition {
            schema: "dbo".to_owned(),
            name: plain.clone(),
            materialized: false,
            source,
            comment: None,
            options: Vec::new(),
            reads: dbo(&[&table]),
        }
    );
    let outer = describe(&mut s, &outer).await;
    assert_eq!(outer.source, outer_source);
    assert_eq!(outer.reads, dbo(&[&plain, &table]));
}

#[tokio::test]
async fn reads_the_clauses_of_a_view() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (table, view) = (name("bound_t"), name("bound"));
    let _cleanup = DropOnExit::new([format!("view dbo.{view}"), format!("table dbo.{table}")]);
    run(&mut s, &format!("create table dbo.{table} (a int, b int)")).await;
    let source = format!("select a, b from dbo.{table} where a > 0");
    run(
        &mut s,
        &format!(
            "create view dbo.{view} (x, [y z]) with schemabinding, view_metadata as {source} \
             with check option"
        ),
    )
    .await;

    let found = describe(&mut s, &view).await;

    assert_eq!(found.source, source);
    assert_eq!(
        found.options,
        [
            "column_list=(x, [y z])",
            "schemabinding=ON",
            "view_metadata=ON",
            "check_option=ON",
        ]
    );
    assert_eq!(found.reads, dbo(&[&table]));
}

#[tokio::test]
async fn brackets_and_comments_do_not_end_the_header() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let view = name("x as ]y");
    let quoted = format!("[{}]", view.replace(']', "]]"));
    let _cleanup = DropOnExit::new([format!("view dbo.{quoted}")]);
    let source = "/* as */ select 1 as [a]] as b] -- as it is";
    run(
        &mut s,
        &format!("create view dbo.{quoted} /* as */ -- as\nas {source}"),
    )
    .await;

    let found = describe(&mut s, &view).await;

    assert_eq!(found.name, view);
    assert_eq!(found.source, source);
    assert_eq!(found.options, Vec::<String>::new());
    assert_eq!(found.reads, []);
}

#[tokio::test]
async fn a_missing_view_is_none_and_an_encrypted_one_is_refused() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (table, view) = (name("not_a_view"), name("encrypted"));
    let _cleanup = DropOnExit::new([format!("view dbo.{view}"), format!("table dbo.{table}")]);
    run(&mut s, &format!("create table dbo.{table} (a int)")).await;
    run(
        &mut s,
        &format!("create view dbo.{view} with encryption as select 1 as a"),
    )
    .await;

    for missing in [&name("absent"), &table] {
        assert_eq!(s.describe_view("dbo", missing).await.unwrap(), None);
    }
    assert_eq!(s.describe_view("absent", &view).await.unwrap(), None);
    let error = s.describe_view("dbo", &view).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert!(error.message.contains(&view), "{}", error.message);
}

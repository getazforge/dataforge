//! Completing names in SQL Server's own quoting, against a real server. It runs when
//! `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests.

use df_core::Explorer;
use df_core::completion::{SuggestionKind, complete};
use df_driver_api::Engine;

use super::support::{DropOnExit, catalog_turn, run, session};

#[tokio::test]
async fn an_alias_offers_its_columns_and_join_follows_the_foreign_key() {
    let _turn = catalog_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let id = std::process::id();
    let (parent, child) = (format!("df it Parent {id}"), format!("df_it_child_{id}"));
    let _cleanup = DropOnExit::new([
        format!("table dbo.{child}"),
        format!("table dbo.[{parent}]"),
    ]);
    for ddl in [
        format!("create table dbo.[{parent}] (id int primary key, [Full Name] varchar(20))"),
        format!(
            "create table dbo.{child} (id int primary key, \
             [order] int references dbo.[{parent}] (id))"
        ),
    ] {
        run(&mut other, &ddl).await;
    }
    let mut explorer = Explorer::new(Box::new(session().await.expect("the port is still set")));

    // SQL Server's default collation reads these names as the ones created.
    let from = format!(" from DBO.[{}] p", parent.to_uppercase());
    let text = format!("select P.{from}");
    let caret = "select P.".len();
    let columns = complete(Engine::SqlServer, &text, caret, None, &mut explorer)
        .await
        .expect("completes");
    let inserts: Vec<_> = columns.iter().map(|s| s.insert.as_str()).collect();
    assert_eq!(inserts, ["id", "[Full Name]"]);

    // Without a dot, the name both tables have is inserted with its alias.
    let text = format!("select {from} join dbo.{child} c on p.id = c.[order]");
    let offered = complete(
        Engine::SqlServer,
        &text,
        "select ".len(),
        None,
        &mut explorer,
    )
    .await
    .expect("completes");
    // Functions follow the columns.
    let columns = offered
        .iter()
        .filter(|s| matches!(s.kind, SuggestionKind::Column { .. }));
    let inserts: Vec<_> = columns.map(|s| s.insert.as_str()).collect();
    assert_eq!(inserts, ["p.id", "[Full Name]", "c.id", "[order]"]);

    let text = format!("select p.[Full Name]{from} join ");
    let joins = complete(Engine::SqlServer, &text, text.len(), None, &mut explorer)
        .await
        .expect("completes");
    assert_eq!(joins[0].kind, SuggestionKind::Join);
    assert_eq!(
        joins[0].insert,
        format!("dbo.{child} d on p.id = d.[order]")
    );
    // The server takes what was offered.
    run(&mut other, &(text + &joins[0].insert)).await;
}

#[tokio::test]
async fn writes_and_calls_are_offered_their_names() {
    let _turn = catalog_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let id = std::process::id();
    let [table, view, function, procedure] =
        ["table", "view", "function", "procedure"].map(|kind| format!("df_it_w_{kind}_{id}"));
    let _cleanup = DropOnExit::new([
        format!("view dbo.{view}"),
        format!("table dbo.{table}"),
        format!("function dbo.{function}"),
        format!("procedure dbo.{procedure}"),
    ]);
    for ddl in [
        format!("create table dbo.{table} (id int, [Total Due] int)"),
        format!("create view dbo.{view} as select id from dbo.{table}"),
        format!("create function dbo.{function}() returns int as begin return 1 end"),
        format!("create procedure dbo.{procedure} as select 1"),
    ] {
        run(&mut other, &ddl).await;
    }
    let mut explorer = Explorer::new(Box::new(session().await.expect("the port is still set")));

    let (table_at, view_at) = (format!("dbo.{table}"), format!("dbo.{view}"));
    let (called, run_it) = (format!("dbo.{function}("), format!("dbo.{procedure}"));
    let cases = [
        ("insert into ".to_owned(), vec![&*table_at, &*view_at]),
        ("merge into ".to_owned(), vec![&*table_at, &*view_at]),
        ("truncate table ".to_owned(), vec![&*table_at]),
        (
            format!("insert into {table_at} ("),
            vec!["id", "[Total Due]"],
        ),
        ("select ".to_owned(), vec![&*called]),
        ("exec ".to_owned(), vec![&*run_it]),
        ("exec dbo.".to_owned(), vec![&*procedure]),
    ];
    for (text, expected) in cases {
        let offered = complete(
            Engine::SqlServer,
            &text,
            text.len(),
            Some("dbo"),
            &mut explorer,
        )
        .await
        .expect("completes");
        // Only this test's own: the database has others.
        let own: Vec<&str> = offered
            .iter()
            .map(|s| s.insert.as_str())
            .filter(|insert| insert.contains("df_it_w_") || text.ends_with('('))
            .collect();
        assert_eq!(own, expected, "{text}");
    }
}

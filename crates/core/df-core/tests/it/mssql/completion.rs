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
    let inserts: Vec<_> = offered.iter().map(|s| s.insert.as_str()).collect();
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

//! Completing names in MySQL's own quoting, against a real server. It runs when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests.

use df_core::Explorer;
use df_core::completion::{SuggestionKind, complete};
use df_driver_api::Engine;

use super::support::{DropOnExit, run, session, var};
use super::turn::shared_turn;

#[tokio::test]
async fn an_alias_offers_its_columns_and_join_follows_the_foreign_key() {
    let _turn = shared_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let id = std::process::id();
    let (parent, child) = (format!("df it Parent {id}"), format!("df_it_child_{id}"));
    let _cleanup = DropOnExit::new([format!("table {child}"), format!("table `{parent}`")]);
    for ddl in [
        format!("create table `{parent}` (id int primary key, `Full Name` varchar(20))"),
        format!(
            "create table {child} (id int primary key, `order` int, \
             foreign key (`order`) references `{parent}` (id))"
        ),
    ] {
        run(&mut other, &ddl).await;
    }
    let mut explorer = Explorer::new(Box::new(session().await.expect("the port is still set")));

    let from = format!(" from `{database}`.`{parent}` p");
    let text = format!("select p.{from}");
    let columns = complete(Engine::MySql, &text, "select p.".len(), None, &mut explorer)
        .await
        .expect("completes");
    let inserts: Vec<_> = columns.iter().map(|s| s.insert.as_str()).collect();
    assert_eq!(inserts, ["`id`", "`Full Name`"]);

    let text = format!("select p.`Full Name`{from} join ");
    let joins = complete(Engine::MySql, &text, text.len(), None, &mut explorer)
        .await
        .expect("completes");
    assert_eq!(joins[0].kind, SuggestionKind::Join);
    assert_eq!(
        joins[0].insert,
        format!("`{database}`.`{child}` `d` on `p`.`id` = `d`.`order`")
    );
    // The server takes what was offered.
    run(&mut other, &(text + &joins[0].insert)).await;
}

//! Completing names in MySQL's own quoting, against a real server. It runs when
//! `DF_TEST_MYSQL_PORT` is set, with the variables of the driver's tests.

use df_core::completion::{SuggestionKind, complete};
use df_core::{Explorer, ParamValues, QueryTab, TxMode};
use df_driver_api::Engine;
use df_driver_mysql::connect;

use super::support::{DropOnExit, run, session, test_server, var};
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
    assert_eq!(inserts, ["id", "`Full Name`"]);

    // Without a dot, the name both tables have is inserted with its alias.
    let text = format!("select {from} join {database}.{child} c on p.id = c.`order`");
    let offered = complete(Engine::MySql, &text, "select ".len(), None, &mut explorer)
        .await
        .expect("completes");
    // Functions follow the columns.
    let columns = offered
        .iter()
        .filter(|s| matches!(s.kind, SuggestionKind::Column { .. }));
    let inserts: Vec<_> = columns.map(|s| s.insert.as_str()).collect();
    assert_eq!(inserts, ["p.id", "`Full Name`", "c.id", "`order`"]);

    let text = format!("select p.`Full Name`{from} join ");
    let joins = complete(Engine::MySql, &text, text.len(), None, &mut explorer)
        .await
        .expect("completes");
    assert_eq!(joins[0].kind, SuggestionKind::Join);
    assert_eq!(
        joins[0].insert,
        format!("{database}.{child} d on p.id = d.`order`")
    );
    // The server takes what was offered.
    run(&mut other, &(text + &joins[0].insert)).await;
}

#[tokio::test]
async fn after_use_the_tables_of_that_database_are_offered_without_it() {
    let _turn = shared_turn().await;
    if std::env::var_os("DF_TEST_MYSQL_CREATE_DATABASE").is_none() {
        eprintln!("DF_TEST_MYSQL_CREATE_DATABASE is not set; skipping");
        return;
    }
    let (Some(mut other), Some((config, password))) = (session().await, test_server(false)) else {
        return;
    };
    let name = format!("df_it_use_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("database {name}")]);
    run(&mut other, &format!("create database {name}")).await;
    run(&mut other, &format!("create table {name}.`Rank` (id int)")).await;
    run(&mut other, &format!("create table {name}.visits (id int)")).await;
    let connection = connect(&config, Some(&password)).await.expect("connects");
    let mut tab = QueryTab::new(Box::new(connection), &config, TxMode::Auto);
    let mut explorer = Explorer::new(Box::new(session().await.expect("the port is still set")));

    let values = ParamValues::default();
    let switch = format!("use {name}");
    let switched = tab.run_statement(&switch, &values).await;
    switched.outcome.expect("switches");

    let text = "select * from ";
    let current = tab.current_schema();
    let offered = complete(Engine::MySql, text, text.len(), current, &mut explorer)
        .await
        .expect("completes");
    let own: Vec<_> = offered.iter().take(2).map(|s| s.insert.as_str()).collect();
    assert_eq!(own, ["`Rank`", "visits"]);
    // The server takes it from the database the session is in.
    let select = format!("{text}{}", own[0]);
    let selected = tab.run_statement(&select, &values).await;
    selected.outcome.expect("runs");
}

#[tokio::test]
async fn writes_and_calls_are_offered_their_names() {
    let _turn = shared_turn().await;
    let Some(mut other) = session().await else {
        return;
    };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let id = std::process::id();
    let [table, view, function, procedure] =
        ["table", "view", "function", "procedure"].map(|kind| format!("df_it_w_{kind}_{id}"));
    let _cleanup = DropOnExit::new([
        format!("view {view}"),
        format!("table {table}"),
        format!("function {function}"),
        format!("procedure {procedure}"),
    ]);
    // As in `actions`: with binary logging on, creating a function takes `SUPER`.
    let functions = std::env::var_os("DF_TEST_MYSQL_CREATE_FUNCTION").is_some();
    for ddl in [
        format!("create table {table} (id int, `Total Due` int)"),
        format!("create view {view} as select id from {table}"),
        format!("create procedure {procedure}() select 1"),
    ] {
        run(&mut other, &ddl).await;
    }
    if functions {
        let create = format!("create function {function}() returns int deterministic return 1");
        run(&mut other, &create).await;
    }
    let mut explorer = Explorer::new(Box::new(session().await.expect("the port is still set")));

    let (called, run_it) = (format!("{function}("), format!("{procedure}("));
    let cases = [
        ("insert into ".to_owned(), vec![&*table, &*view]),
        ("update ".to_owned(), vec![&*table, &*view]),
        ("truncate table ".to_owned(), vec![&*table]),
        (format!("insert into {table} ("), vec!["id", "`Total Due`"]),
        (format!("insert into {view} ("), vec!["id"]),
        ("call ".to_owned(), vec![&*run_it]),
        (format!("call {database}."), vec![&*run_it]),
    ];
    let select = functions.then(|| ("select ".to_owned(), vec![&*called]));
    for (text, expected) in cases.into_iter().chain(select) {
        let offered = complete(
            Engine::MySql,
            &text,
            text.len(),
            Some(&database),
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

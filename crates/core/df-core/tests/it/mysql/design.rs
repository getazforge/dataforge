//! Changing a table through its draft, on MySQL.

use df_core::{QueryTab, TxMode};
use df_driver_api::Engine;

use super::support::{DropOnExit, connect_test, run, session, test_server, var};
use super::turn::shared_turn;
use crate::design::{Design, NUMBERED_KEY_EDITS, numbered_setup, setup};

#[tokio::test]
async fn a_table_takes_every_change_of_its_draft() {
    let _turn = shared_turn().await;
    let Some(mut catalog) = session().await else {
        return;
    };
    let schema = var("DF_TEST_MYSQL_DB", "shop");
    let parent = format!("df_it_design_p_{}", std::process::id());
    let table = format!("df_it_design_t_{}", std::process::id());
    let numbered = format!("df_it_design_n_{}", std::process::id());
    let _cleanup = DropOnExit::new([
        format!("table {table}"),
        format!("table {parent}"),
        format!("table {numbered}"),
    ]);
    for statement in setup(&schema, &parent, &table) {
        run(&mut catalog, &statement).await;
    }
    let (config, _) = test_server(false).expect("the session was opened with it");
    let other = connect_test(false).await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    let design = Design {
        engine: Engine::MySql,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: &parent,
        table: &table,
    };
    design.change_every_part().await;

    // The parent is free by now: its foreign key was removed.
    run(&mut catalog, &format!("alter table {parent} add name text")).await;
    let index = format!("create index by_name on {parent} ((lower(left(name, 9))))");
    run(&mut catalog, &index).await;
    let design = Design {
        engine: Engine::MySql,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: &parent,
        table: &parent,
    };
    design.remove_an_indexed_column().await;

    for statement in [
        format!("create table {numbered} (id int not null primary key)"),
        format!("insert into {numbered} values (3)"),
    ] {
        run(&mut catalog, &statement).await;
    }
    let design = Design {
        engine: Engine::MySql,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: &parent,
        table: &numbered,
    };
    design.number_columns().await;
}

#[tokio::test]
async fn a_numbered_column_loses_its_key() {
    let _turn = shared_turn().await;
    let Some(mut catalog) = session().await else {
        return;
    };
    let schema = var("DF_TEST_MYSQL_DB", "shop");
    let table = format!("df_it_design_k_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {table}")]);
    let (config, _) = test_server(false).expect("the session was opened with it");
    let other = connect_test(false).await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    for (what, edit, expected) in NUMBERED_KEY_EDITS {
        for statement in numbered_setup(&table) {
            run(&mut catalog, &statement).await;
        }
        let design = Design {
            engine: Engine::MySql,
            catalog: &mut catalog,
            tab: &mut tab,
            schema: &schema,
            parent: &table,
            table: &table,
        };
        assert_eq!(design.change_numbered_key(edit).await, expected, "{what}");
    }
}

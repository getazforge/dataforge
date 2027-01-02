//! Changing a table through its draft, on MariaDB, which keeps a column's check inside it.

use df_core::{QueryTab, TxMode};
use df_driver_api::Engine;

use super::{database, table_name};
use crate::design::{Design, NUMBERED_KEY_EDITS, numbered_setup, setup};
use crate::mysql::support::{DropOnExit, mariadb_session, run, server_of};

#[tokio::test]
async fn a_table_takes_every_change_of_its_draft() {
    let Some(mut catalog) = mariadb_session().await else {
        return;
    };
    let schema = database();
    let parent = format!("df_it_design_p_{}", std::process::id());
    let table = format!("df_it_design_t_{}", std::process::id());
    let numbered = format!("df_it_design_n_{}", std::process::id());
    let drops = [
        format!("table {table}"),
        format!("table {parent}"),
        format!("table {numbered}"),
    ];
    let _cleanup = DropOnExit::on(Engine::MariaDb, drops);
    for statement in setup(&schema, &parent, &table) {
        run(&mut catalog, &statement).await;
    }
    let (config, _) = server_of(Engine::MariaDb, false).expect("the session was opened with it");
    let other = mariadb_session().await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    let design = Design {
        engine: Engine::MariaDb,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: &parent,
        table: &table,
    };
    design.change_every_part().await;

    for statement in [
        format!("create table {numbered} (id int not null primary key)"),
        format!("insert into {numbered} values (3)"),
    ] {
        run(&mut catalog, &statement).await;
    }
    let design = Design {
        engine: Engine::MariaDb,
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
    let Some(mut catalog) = mariadb_session().await else {
        return;
    };
    let schema = database();
    let (table, _cleanup) = table_name("design_k");
    let (config, _) = server_of(Engine::MariaDb, false).expect("the session was opened with it");
    let other = mariadb_session().await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    for (what, edit, expected) in NUMBERED_KEY_EDITS {
        for statement in numbered_setup(&table) {
            run(&mut catalog, &statement).await;
        }
        let design = Design {
            engine: Engine::MariaDb,
            catalog: &mut catalog,
            tab: &mut tab,
            schema: &schema,
            parent: &table,
            table: &table,
        };
        assert_eq!(design.change_numbered_key(edit).await, expected, "{what}");
    }
}

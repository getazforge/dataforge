//! Changing a table through its draft, on SQL Server.

use df_core::{QueryTab, TxMode};
use df_driver_api::Engine;

use super::support::{DropOnExit, catalog_turn, run, session, test_server};
use crate::design::{Design, setup};

#[tokio::test]
async fn a_table_takes_every_change_of_its_draft() {
    let _turn = catalog_turn().await;
    let Some(mut catalog) = session().await else {
        return;
    };
    let parent = format!("df_it_design_p_{}", std::process::id());
    let table = format!("df_it_design_t_{}", std::process::id());
    let numbered = format!("df_it_design_n_{}", std::process::id());
    let drops = [
        format!("table dbo.{table}"),
        format!("table dbo.{parent}"),
        format!("table dbo.{numbered}"),
    ];
    let _cleanup = DropOnExit::new(drops);
    for statement in setup("dbo", &parent, &table) {
        run(&mut catalog, &statement).await;
    }
    let (config, _) = test_server().expect("the session was opened with it");
    let other = session().await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    let design = Design {
        engine: Engine::SqlServer,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: "dbo",
        parent: &parent,
        table: &table,
    };
    design.change_every_part().await;

    for statement in [
        format!("create table dbo.{numbered} (id int not null primary key)"),
        format!("insert into dbo.{numbered} values (3)"),
    ] {
        run(&mut catalog, &statement).await;
    }
    let design = Design {
        engine: Engine::SqlServer,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: "dbo",
        parent: &parent,
        table: &numbered,
    };
    design.number_columns().await;
}

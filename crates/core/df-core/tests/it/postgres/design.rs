//! Changing a table through its draft, on PostgreSQL.

use df_core::{QueryTab, TxMode};
use df_driver_api::Engine;

use super::view_ddl::{config, run, session};
use crate::design::{Design, setup};
use crate::guard::DropGuard;

#[tokio::test]
async fn a_table_takes_every_change_of_its_draft() {
    let Some(mut catalog) = session().await else {
        return;
    };
    let schema = format!("df_it_design_{}", std::process::id());
    let _guard = DropGuard::schema(&schema);
    run(
        &mut catalog,
        &format!("drop schema if exists {schema} cascade"),
    )
    .await;
    run(&mut catalog, &format!("create schema {schema}")).await;
    for statement in setup(&schema, "p", "t") {
        run(&mut catalog, &statement).await;
    }
    let (config, _) = config().expect("the session was opened with it");
    let other = session().await.expect("as the first");
    let mut tab = QueryTab::new(Box::new(other), &config, TxMode::Auto);

    let design = Design {
        engine: Engine::Postgres,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: "p",
        table: "t",
    };
    design.change_every_part().await;

    let table = format!("create table {schema}.u (id int, name text)");
    run(&mut catalog, &table).await;
    let index = format!("create index by_name on {schema}.u (lower(name))");
    run(&mut catalog, &index).await;
    let design = Design {
        engine: Engine::Postgres,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: "p",
        table: "u",
    };
    design.remove_an_indexed_column().await;

    for statement in [
        "create table {s}.n (id int primary key)",
        "insert into {s}.n values (3)",
    ] {
        run(&mut catalog, &statement.replace("{s}", &schema)).await;
    }
    let design = Design {
        engine: Engine::Postgres,
        catalog: &mut catalog,
        tab: &mut tab,
        schema: &schema,
        parent: "p",
        table: "n",
    };
    design.number_columns().await;
}

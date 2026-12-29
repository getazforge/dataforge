//! The tables, view, sequence and writing function each engine is read through.

use df_driver_api::Engine;

use crate::sources::Direct;

pub const TABLE: &str = "mcp_it_items";
const LONG: usize = 10_000;

pub async fn create_data(direct: &mut Direct, engine: Engine) {
    drop_data(direct, engine).await;
    let text = match engine {
        Engine::SqlServer => "varchar(max)",
        _ => "text",
    };
    direct
        .run(&format!(
            "create table {TABLE} (id int not null primary key, name varchar(40) unique, note {text})"
        ))
        .await;
    let long = "n".repeat(LONG);
    direct
        .run(&format!(
            "insert into {TABLE} values (1, 'one', '{long}'), (2, 'two', null), (3, 'three', 'c')"
        ))
        .await;
    direct
        .run(&format!(
            "create view mcp_it_view as select id from {TABLE}"
        ))
        .await;
    match engine {
        Engine::Postgres => {
            direct.run("create sequence mcp_it_seq").await;
            direct
                .run(
                    "create function mcp_it_write() returns int language sql as \
                     'delete from mcp_it_items; select 1'",
                )
                .await;
        }
        Engine::MySql | Engine::MariaDb => {
            direct
                .run(
                    "create function mcp_it_write() returns int deterministic \
                     modifies sql data begin delete from mcp_it_items; return 1; end",
                )
                .await;
            // The reading login may call it: the refusal has to be the transaction's.
            direct
                .run("grant execute on function shop.mcp_it_write to 'audit'@'%'")
                .await;
            if engine == Engine::MariaDb {
                direct.run("create sequence mcp_it_seq").await;
                direct
                    .run("grant select, insert on shop.mcp_it_seq to 'audit'@'%'")
                    .await;
            }
        }
        Engine::SqlServer => direct.run("create sequence mcp_it_seq start with 1").await,
        _ => {}
    }
}

pub async fn drop_data(direct: &mut Direct, engine: Engine) {
    direct.run("drop view if exists mcp_it_view").await;
    direct.run(&format!("drop table if exists {TABLE}")).await;
    direct.run("drop table if exists mcp_it_new").await;
    if matches!(engine, Engine::Postgres | Engine::MySql | Engine::MariaDb) {
        direct.run("drop function if exists mcp_it_write").await;
    }
    if matches!(
        engine,
        Engine::Postgres | Engine::MariaDb | Engine::SqlServer
    ) {
        direct.run("drop sequence if exists mcp_it_seq").await;
    }
}

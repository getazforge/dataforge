//! The diagram of a database. Needs an account that may create one, as
//! `DF_TEST_MARIADB_CREATE_DATABASE` says.

use df_driver_api::Engine;

use crate::diagram::same_cards_as_table_by_table;
use crate::mysql::support::{DropOnExit, mariadb_session, run};

#[tokio::test]
async fn the_cards_read_at_once_are_those_read_one_by_one() {
    if std::env::var_os("DF_TEST_MARIADB_CREATE_DATABASE").is_none() {
        eprintln!("DF_TEST_MARIADB_CREATE_DATABASE is not set; skipping");
        return;
    }
    let Some(mut session) = mariadb_session().await else {
        return;
    };
    let name = format!("df_it_diagram_{}", std::process::id());
    let _cleanup = DropOnExit::on(Engine::MariaDb, [format!("database {name}")]);
    run(&mut session, &format!("create database {name}")).await;
    let tables = [
        format!(
            "create table {name}.parent (region char(2), `Order No` int, note text,
                 primary key (`Order No`, region))"
        ),
        format!(
            "create table {name}.child (
                 id bigint unsigned auto_increment primary key, region char(2) not null,
                 number int, state enum('new', 'it''s') comment 'Where it is',
                 unique (number, region), index by_state (state),
                 foreign key (number, region) references {name}.parent (`Order No`, region)
                     on delete cascade)"
        ),
        format!("create table {name}.by_prefix (code text, primary key (code(10)))"),
    ];
    for sql in &tables {
        run(&mut session, sql).await;
    }
    same_cards_as_table_by_table(Box::new(session), &name).await;
}

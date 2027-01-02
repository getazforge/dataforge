//! The diagram of a schema: what its cards show, and opening a large one.

use std::time::Instant;

use df_core::{Diagram, Explorer};

use crate::diagram::same_cards_as_table_by_table;
use crate::failed_commit::{pg, pg_config};
use crate::guard::DropGuard;

/// Run in release; the time it prints is the one to compare before and after a change.
#[tokio::test]
#[ignore = "creates a schema of 200 tables to time its diagram"]
async fn times_the_diagram_of_a_large_schema() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let mut session = pg(&config, &password).await;
    let drop = "drop schema if exists df_diagram_large cascade";
    let tables = "do $do$ begin for n in 1..200 loop execute format('
        create table df_diagram_large.t%1$s (
            id int primary key,
            parent int references df_diagram_large.t%2$s,
            name text not null default ''x'',
            price numeric(10, 2)
        );
        create index on df_diagram_large.t%1$s (name);
        comment on table df_diagram_large.t%1$s is ''table %1$s'';
        comment on column df_diagram_large.t%1$s.price is ''price %1$s''
        ', n, greatest(n - 1, 1)); end loop; end $do$";
    for sql in [drop, "create schema df_diagram_large", tables] {
        session.execute(sql, 0).await.unwrap();
    }

    let mut opened = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        // As the app does: on a session of its own, with nothing cached.
        let mut explorer = Explorer::new(pg(&config, &password).await);
        let diagram = Diagram::load(&mut explorer, "df_diagram_large").await;
        println!("opened in {:?}", start.elapsed());
        opened.push(diagram);
    }
    session.execute(drop, 0).await.unwrap();

    for diagram in opened {
        let diagram = diagram.unwrap();
        assert_eq!((diagram.nodes().len(), diagram.edges().len()), (200, 200));
        for node in diagram.nodes() {
            let number = &node.table[1..];
            assert_eq!(node.comments.own, Some(format!("table {number}")));
            assert_eq!(node.comments.columns["price"], format!("price {number}"));
        }
    }
}

#[tokio::test]
async fn the_cards_read_at_once_are_those_read_one_by_one() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let schema = format!("df_diagram_{}", std::process::id());
    let _cleanup = DropGuard::schema(&schema);
    let _parts = DropGuard::schema(&format!("{schema}_parts"));
    let mut session = pg(&config, &password).await;
    for sql in [
        format!("create schema {schema}"),
        format!("create type {schema}.state as enum ('new', 'old')"),
        format!(
            "create table {schema}.parent (
                 region char(2), \"Order No\" int, note text,
                 primary key (\"Order No\", region) include (note))"
        ),
        format!(
            "create table {schema}.child (
                 id bigint generated always as identity primary key,
                 region char(2) not null, number int, price numeric(10, 2) default 0,
                 unique (number, region),
                 foreign key (number, region) references {schema}.parent on delete cascade)"
        ),
        format!("create index on {schema}.child (lower(region)) where price > 0"),
        format!("comment on column {schema}.child.price is 'With taxes'"),
        format!(
            "create table {schema}.without_key (at timestamptz(3), tags text[], state {schema}.state)"
        ),
        format!("create table {schema}.parted (id int primary key) partition by range (id)"),
        // Listed by itself, as its parent is in another schema; it only adds to it.
        format!("create schema {schema}_parts"),
    ] {
        session.execute(&sql, 0).await.expect(&sql);
    }
    let partition = format!(
        "create table {schema}_parts.part partition of {schema}.parted for values from (0) to (9)"
    );
    session.execute(&partition, 0).await.unwrap();

    for schema in [&schema, &format!("{schema}_parts")] {
        same_cards_as_table_by_table(pg(&config, &password).await, schema).await;
    }
}

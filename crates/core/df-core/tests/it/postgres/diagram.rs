//! Opening the diagram of a large schema.

use std::time::Instant;

use df_core::{Diagram, Explorer};

use crate::failed_commit::{pg, pg_config};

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

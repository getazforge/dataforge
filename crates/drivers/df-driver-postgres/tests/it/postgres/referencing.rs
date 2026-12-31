//! The foreign keys that point to a table.

use df_driver_api::Session;

use super::driver::{run, session};

#[tokio::test]
async fn finds_the_foreign_keys_that_point_to_a_table() {
    let Some(mut s) = session().await else { return };
    let schema = format!("df_it_refs_{}", std::process::id());
    let cleanup = format!("drop schema if exists {schema}, {schema}_b cascade");
    run(&mut s, &cleanup).await;
    for ddl in [
        "create schema {s}",
        "create schema {s}_b",
        "create table {s}.t (a int, b int, up_a int, up_b int, primary key (a, b), \
           constraint up foreign key (up_a, up_b) references {s}.t (a, b))",
        // A partitioned table repeats its key in each partition.
        "create table {s}_b.\"Log\" (x int, y int, constraint of_t foreign key (y, x) \
           references {s}.t (a, b)) partition by list (x)",
        "create table {s}_b.log_1 partition of {s}_b.\"Log\" for values in (1)",
        // So does a table that points to one, for each of its partitions.
        "create table {s}.parts (id int primary key) partition by list (id)",
        "create table {s}.part_1 partition of {s}.parts for values in (1)",
        "create table {s}.on_parts (part int constraint of_parts references {s}.parts)",
    ] {
        run(&mut s, &ddl.replace("{s}", &schema)).await;
    }
    let mut found = Vec::new();
    for table in ["t", "parts", "part_1", "on_parts", "missing"] {
        found.push(s.referencing_keys(&schema, table).await);
    }
    run(&mut s, &cleanup).await;

    let found: Vec<Vec<_>> = found
        .into_iter()
        .map(|keys| {
            let keys = keys.expect("reads the catalog").into_iter();
            keys.map(|found| {
                assert_eq!(found.key.referenced_schema, schema);
                let schema = found.schema.replace(&schema, "s");
                let columns = found.key.columns.join(" ");
                let referenced = found.key.referenced_columns.join(" ");
                format!("{schema}.{} {columns} > {referenced}", found.table)
            })
            .collect()
        })
        .collect();
    assert_eq!(found[0], ["s.t up_a up_b > a b", "s_b.Log y x > a b"]);
    assert_eq!(found[1], ["s.on_parts part > id"]);
    assert_eq!(found[2], ["s.on_parts part > id"]);
    assert!(found[3].is_empty() && found[4].is_empty());
}

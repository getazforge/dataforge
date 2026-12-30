//! Listing and describing against a real server; `driver.rs` names the variables.

use crate::support::{DropOnExit, run, session, var};
use df_driver_api::{RoutineKind, SchemaObjects, Session};

#[tokio::test]
async fn describes_a_keyed_table() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let parent = format!("df_it_parent_{}", std::process::id());
    let child = format!("df_it_child_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {child}"), format!("table {parent}")]);
    run(
        &mut s,
        &format!("create table {parent} (a int, b int, primary key (b, a))"),
    )
    .await;
    // The unique key and the foreign key share a name, which MySQL allows.
    run(
        &mut s,
        &format!(
            "create table {child} (id int auto_increment primary key, a int not null, \
             b int, state enum('new', 'it''s', 'a\\\\b') not null, label varchar(20), \
             unique key `{child}_ref` (label), key by_state (state), key by_ref (b, a), \
             constraint `{child}_ref` foreign key (b, a) references {parent} (b, a))"
        ),
    )
    .await;

    let details = s.describe_table(&database, &child).await.unwrap();

    let columns: Vec<(&str, &str, bool)> = details
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str(), c.nullable))
        .collect();
    assert_eq!(columns[0], ("id", "int", false));
    assert_eq!(columns[1], ("a", "int", false));
    assert_eq!(columns[2], ("b", "int", true));
    assert_eq!(columns[4], ("label", "varchar(20)", true));
    assert_eq!(details.columns[3].enum_labels, ["new", "it's", "a\\b"]);
    let keys: Vec<(bool, Vec<&str>)> = details
        .keys
        .iter()
        .map(|k| (k.primary, k.columns.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(keys.contains(&(true, vec!["id"])), "{keys:?}");
    assert!(keys.contains(&(false, vec!["label"])), "{keys:?}");
    let [foreign] = details.foreign_keys.as_slice() else {
        panic!("{:?}", details.foreign_keys);
    };
    assert_eq!(foreign.columns, ["b", "a"]);
    assert_eq!(foreign.referenced_schema, database);
    assert_eq!(foreign.referenced_table, parent);
    assert_eq!(foreign.referenced_columns, ["b", "a"]);
    let indexes: Vec<(&str, bool)> = details
        .indexes
        .iter()
        .map(|i| (i.name.as_str(), i.unique))
        .collect();
    assert!(indexes.contains(&("PRIMARY", true)), "{indexes:?}");
    assert!(indexes.contains(&("by_state", false)), "{indexes:?}");
    assert_eq!(details.row_locator, None);
}

#[tokio::test]
async fn a_keyless_table_has_no_key_and_no_row_locator() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let table = format!("df_it_keyless_{}", std::process::id());
    run(&mut s, &format!("drop table if exists {table}")).await;
    run(
        &mut s,
        &format!("create table {table} (label varchar(20), qty int)"),
    )
    .await;

    let details = s.describe_table(&database, &table).await.unwrap();
    run(&mut s, &format!("drop table {table}")).await;

    assert_eq!(details.columns.len(), 2);
    assert_eq!(details.keys, []);
    assert_eq!(details.primary_key(), None);
    assert_eq!(details.row_locator, None);
    let missing = s.describe_table(&database, &table).await.unwrap();
    assert_eq!(missing.columns, []);
}

#[tokio::test]
async fn lists_a_databases_tables_views_and_routines() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    // The database may hold anything else, or nothing: only these names are asserted.
    let prefix = format!("df_it_{}_", std::process::id());
    let name = |suffix: &str| format!("{prefix}{suffix}");
    let [first, second, partitioned] = ["a_table", "b_table", "c_partitioned"].map(name);
    let view = name("view");
    let procedures = ["a_procedure", "c_procedure"].map(name);
    // With binary logging on, creating a function takes `SUPER` or
    // `log_bin_trust_function_creators`, so this one is asked for.
    let function = std::env::var_os("DF_TEST_MYSQL_CREATE_FUNCTION").map(|_| name("b_function"));
    let mut created = vec![
        format!("view {view}"),
        format!("procedure {}", procedures[0]),
        format!("procedure {}", procedures[1]),
        format!("table {first}"),
        format!("table {second}"),
        format!("table {partitioned}"),
    ];
    created.extend(function.iter().map(|f| format!("function {f}")));
    let _cleanup = DropOnExit::new(created);
    // Created against name order, so the order listed is the query's.
    run(
        &mut s,
        &format!("create table {partitioned} (id int) partition by hash (id) partitions 2"),
    )
    .await;
    run(&mut s, &format!("create table {second} (id int)")).await;
    run(&mut s, &format!("create table {first} (id int)")).await;
    run(&mut s, &format!("create view {view} as select 1 as one")).await;
    for procedure in procedures.iter().rev() {
        run(&mut s, &format!("create procedure {procedure}() select 1")).await;
    }
    if let Some(function) = &function {
        let create = format!("create function {function}() returns int deterministic return 1");
        run(&mut s, &create).await;
    }
    s.take_sent();

    let objects = s.list_schema(&database).await.unwrap();

    let tables: Vec<_> = objects
        .tables
        .iter()
        .filter(|t| t.name.starts_with(&prefix))
        .map(|t| (t.name.as_str(), t.partitioned, t.partitions.len()))
        .collect();
    assert_eq!(
        tables,
        [
            (first.as_str(), false, 0),
            (second.as_str(), false, 0),
            (partitioned.as_str(), true, 0),
        ]
    );
    let views: Vec<_> = objects
        .views
        .iter()
        .filter(|n| n.starts_with(&prefix))
        .collect();
    assert_eq!(views, [&view]);
    let routines: Vec<_> = objects
        .routines
        .iter()
        .filter(|r| r.name.starts_with(&prefix))
        .map(|r| (r.name.as_str(), r.kind, r.arguments.as_str()))
        .collect();
    let [a, c] = procedures
        .each_ref()
        .map(|p| (p.as_str(), RoutineKind::Procedure, ""));
    let mut expected = vec![a, c];
    if let Some(function) = &function {
        expected.insert(1, (function.as_str(), RoutineKind::Function, ""));
    }
    assert_eq!(routines, expected);
    assert!(objects.materialized_views.is_empty());
    // The database's name is bound, never written into a statement.
    assert!(s.take_sent().iter().all(|sql| !sql.contains(&database)));
}

#[tokio::test]
async fn a_database_that_does_not_exist_lists_nothing() {
    let Some(mut s) = session().await else { return };
    let objects = s.list_schema("df_it_no_such_database").await.unwrap();
    assert_eq!(objects, SchemaObjects::default());
}

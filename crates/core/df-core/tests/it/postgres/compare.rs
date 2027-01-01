//! A structure compare with a column left out: the server takes the script.

use df_core::{Difference, TxState, compare_schemas};
use df_driver_api::Engine;

use crate::failed_commit::{pg, pg_config};

/// Compares a schema made by `origin` with one made by `target`, leaves out the missing
/// column `t.price`, and applies the script, then the one with the column ticked back.
/// Gives the first of the two scripts.
async fn applied_without_price(name: &str, origin: &str, target: &str) -> Option<String> {
    let (config, password) = pg_config()?;
    let mut session = pg(&config, &password).await;
    let schemas = [format!("df_{name}_a"), format!("df_{name}_b")];
    for (schema, sql) in schemas.iter().zip([origin, target]) {
        for sql in [
            format!("drop schema if exists {schema} cascade"),
            format!("create schema {schema}"),
            format!("set search_path to {schema}"),
        ]
        .iter()
        .map(String::as_str)
        .chain(df_sql::split(sql).iter().map(|statement| statement.text))
        {
            session.execute(sql, 0).await.unwrap();
        }
    }
    let [from, to] = &schemas;
    let mut comparison =
        compare_schemas(Engine::Postgres, session.as_mut(), TxState::Idle, from, to)
            .await
            .unwrap();
    let price = comparison
        .differences
        .iter()
        .position(|difference| {
            matches!(difference, Difference::MissingColumn { table, column }
                if table == "t" && column.name == "price")
        })
        .expect("price is missing");
    comparison.left_out.insert(price);
    let without = comparison.statements(false);
    comparison.left_out.clear();
    for script in [&without, &comparison.statements(false)] {
        session.execute("begin", 0).await.unwrap();
        for statement in script {
            let applied = session.execute(statement, 0).await;
            applied.unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
        session.execute("rollback", 0).await.unwrap();
    }
    for schema in &schemas {
        let drop = format!("drop schema {schema} cascade");
        session.execute(&drop, 0).await.unwrap();
    }
    Some(without.join(";\n"))
}

#[tokio::test]
async fn a_new_table_goes_without_its_keys_to_what_is_left_out() {
    let script = applied_without_price(
        "compare_keys",
        "create table t (id int primary key, code int, price int);
         create unique index on t (price);
         create unique index on t (code) include (price);
         create unique index on t (id) include (price);
         create table u (
             price int references t (price),
             code int references t (code),
             id int references t
         )",
        "create table t (id int primary key, code int)",
    )
    .await;
    let Some(script) = script else { return };
    // The primary key of the target still backs the last one.
    assert_eq!(script.matches("REFERENCES").count(), 1, "{script}");
}

#[tokio::test]
async fn a_generated_column_goes_out_with_the_column_it_reads() {
    let script = applied_without_price(
        "compare_generated",
        "create table t (
             id int primary key,
             price int,
             doubled int generated always as (price * 2) stored
         );
         create unique index on t (doubled);
         create table u (doubled int references t (doubled))",
        "create table t (id int primary key)",
    )
    .await;
    let Some(script) = script else { return };
    assert!(!script.contains("add column doubled"), "{script}");
    assert!(!script.contains("REFERENCES"), "{script}");
}

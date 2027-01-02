//! A structure compare with a column left out: the server takes the script.

use std::time::Instant;

use df_core::{Difference, TxState, compare_schemas};
use df_driver_api::{Engine, Session};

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

/// Run in release; the time it prints is the one to compare before and after a change.
#[tokio::test]
#[ignore = "creates two schemas of 2,000 tables"]
async fn times_the_compare_of_two_large_schemas() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let mut session = pg(&config, &password).await;
    let schemas = ["df_compare_large_a", "df_compare_large_b"];
    for schema in schemas {
        drop_large(session.as_mut(), schema).await;
        let create = format!("create schema {schema}");
        session.execute(&create, 0).await.unwrap();
        let table = format!(
            "create table {schema}.t%1$s (id int primary key, parent int references {schema}.t%1$s, \
             name text not null default ''x'', price numeric(10, 2)); \
             create index on {schema}.t%1$s (name)"
        );
        for_each_large(session.as_mut(), &table).await;
    }

    let [from, to] = schemas;
    for _ in 0..3 {
        let start = Instant::now();
        let compared =
            compare_schemas(Engine::Postgres, session.as_mut(), TxState::Idle, from, to).await;
        println!("compared in {:?}", start.elapsed());
        let compared = compared.unwrap();
        assert_eq!(compared.tables.len(), 2000);
        assert!(compared.differences.is_empty());
    }
    for schema in schemas {
        drop_large(session.as_mut(), schema).await;
    }
}

async fn drop_large(session: &mut dyn Session, schema: &str) {
    for_each_large(session, &format!("drop table if exists {schema}.t%1$s")).await;
    let drop = format!("drop schema if exists {schema} cascade");
    session.execute(&drop, 0).await.unwrap();
}

/// Runs `sql` with `%1$s` replaced by each table's number, in transactions small enough
/// for the server's lock table.
async fn for_each_large(session: &mut dyn Session, sql: &str) {
    for first in (1..=2000).step_by(200) {
        let last = first + 199;
        let block = format!(
            "do $do$ begin for n in {first}..{last} loop execute format('{sql}', n); end loop; end $do$"
        );
        session.execute(&block, 0).await.unwrap();
    }
}

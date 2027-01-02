//! Plan trees of a real server's `sales` schema. Runs when `DF_TEST_PG_PORT` is set;
//! see `df-driver-postgres/tests/it/postgres/driver.rs` for the variables.

use df_core::plan::{PlanNode, analyzed_plan, plan_tree};
use df_core::{CoreError, QueryTab, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, SslMode};
use df_driver_postgres::connect;

pub(super) async fn tab(mode: TxMode) -> Option<QueryTab> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    let session = connect(&config, Some(&password)).await.expect("connects");
    Some(QueryTab::new(Box::new(session), &config, mode))
}

async fn plan(tab: &mut QueryTab, statement: &str) -> Result<PlanNode, CoreError> {
    plan_tree(Engine::Postgres, tab, statement).await
}

fn nodes(root: &PlanNode) -> Vec<&PlanNode> {
    let mut found = vec![root];
    for child in &root.children {
        found.extend(nodes(child));
    }
    found
}

async fn count(tab: &mut QueryTab, sql: &str) -> String {
    let result = tab.run_statement(sql, &Default::default()).await;
    let Ok(ExecOutcome::Rows(set)) = result.outcome else {
        panic!("`{sql}` returned no rows: {:?}", result.outcome);
    };
    set.rows[0][0].clone().unwrap()
}

#[tokio::test]
async fn a_join_reads_both_tables_through_their_indexes() {
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };

    let root = plan(
        &mut tab,
        "select * from sales.orders o join sales.customers c on c.id = o.customer_id \
         where o.id = 1",
    )
    .await
    .unwrap();

    assert_eq!(root.join_type.as_deref(), Some("Inner"));
    assert!(root.total_cost.unwrap() > root.startup_cost.unwrap());
    let scans: Vec<_> = root
        .children
        .iter()
        .map(|n| (n.alias.as_deref(), n.index.as_deref(), n.estimated_rows))
        .collect();
    assert_eq!(
        scans,
        [
            (Some("o"), Some("orders_pkey"), Some(1.0)),
            (Some("c"), Some("customers_pkey"), Some(1.0))
        ]
    );
}

#[tokio::test]
async fn a_sorted_cte_keeps_its_keys_and_subplan() {
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };

    let root = plan(
        &mut tab,
        "with x as materialized (select id, total from sales.orders) \
         select * from x order by total desc, id;",
    )
    .await
    .unwrap();

    let sort = nodes(&root)
        .into_iter()
        .find(|n| n.node_type == "Sort")
        .expect("sorts");
    assert_eq!(sort.sort_keys, ["x.total DESC", "x.id"]);
    let subplan = ("Subplan Name".to_owned(), "CTE x".to_owned());
    assert!(nodes(&root).iter().any(|n| n.extra.contains(&subplan)));
}

#[tokio::test]
async fn explaining_a_delete_deletes_nothing() {
    // Manual mode: were the delete executed, closing without a commit undoes it.
    let Some(mut tab) = tab(TxMode::Manual).await else {
        return;
    };
    let rows = "select count(*) from sales.order_items";
    let before = count(&mut tab, rows).await;
    assert_ne!(before, "0");

    let root = plan(&mut tab, "delete from sales.order_items")
        .await
        .unwrap();

    let after = count(&mut tab, rows).await;
    tab.rollback().await.unwrap();
    assert_eq!(root.node_type, "ModifyTable");
    assert_eq!(root.relation.as_deref(), Some("order_items"));
    assert_eq!(after, before);
}

#[tokio::test]
async fn an_analyzed_read_has_its_real_rows_times_and_loops() {
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    let read = "select * from sales.orders o join sales.customers c on c.id = o.customer_id \
                where o.id < 4";

    let plan = analyzed_plan(Engine::Postgres, &mut tab, read)
        .await
        .unwrap();

    let root = plan.tree.unwrap();
    assert_eq!((root.actual_rows, root.loops), (Some(3.0), Some(1.0)));
    assert!(root.actual_time > Some(0.0), "{root:?}");
    assert!(root.estimated_rows.is_some());
    let buffers = |node: &PlanNode| {
        node.extra
            .iter()
            .any(|(name, _)| name == "Shared Hit Blocks")
    };
    assert!(buffers(&root), "{root:?}");

    let estimated = self::plan(&mut tab, read).await.unwrap();
    assert_eq!((estimated.actual_rows, estimated.loops), (None, None));
}

#[tokio::test]
async fn analyzing_a_delete_deletes_once_in_the_open_transaction() {
    let Some(mut tab) = tab(TxMode::Manual).await else {
        return;
    };
    let rows = "select count(*) from sales.order_items where order_id = 1";
    let before = count(&mut tab, rows).await;
    assert_ne!(before, "0");

    let plan = analyzed_plan(
        Engine::Postgres,
        &mut tab,
        "delete from sales.order_items where order_id = 1",
    )
    .await
    .unwrap();

    let after = count(&mut tab, rows).await;
    tab.rollback().await.unwrap();
    let deleted = plan.tree.unwrap().children[0].actual_rows;
    assert_eq!(deleted, Some(before.parse().unwrap()));
    assert_eq!(after, "0");
}

#[tokio::test]
async fn a_statement_the_server_refuses_is_its_error() {
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };

    let refused = plan(&mut tab, "select * from sales.no_such_table").await;

    let code = refused
        .as_ref()
        .err()
        .and_then(CoreError::driver_error)
        .and_then(|e| e.code.as_deref());
    assert_eq!(code, Some("42P01"), "{refused:?}");
}

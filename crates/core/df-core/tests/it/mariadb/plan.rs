use df_core::plan::{PlanNode, analyzed_plan};
use df_core::{QueryTab, TxMode};
use df_driver_api::{Engine, ExecOutcome};

use super::table_name;
use crate::mysql::support::{mariadb_session, server_of};
use crate::mysql::turn::shared_turn;

async fn tab() -> Option<QueryTab> {
    let session = mariadb_session().await?;
    let (config, _) = server_of(Engine::MariaDb, false).expect("the session was opened with it");
    Some(QueryTab::new(Box::new(session), &config, TxMode::Auto))
}

fn reading<'a>(node: &'a PlanNode, relation: &str) -> Option<&'a PlanNode> {
    if node.relation.as_deref() == Some(relation) {
        return Some(node);
    }
    node.children.iter().find_map(|c| reading(c, relation))
}

#[tokio::test]
async fn an_analyzed_join_has_its_real_rows() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    let join = "select * from customers c join orders o on o.customer_id = c.id \
                where c.id between 1 and 3";

    let plan = analyzed_plan(Engine::MariaDb, &mut tab, join)
        .await
        .unwrap();

    let root = plan.tree.unwrap();
    let customers = reading(&root, "c").expect("reads customers");
    assert_eq!(
        (customers.actual_rows, customers.loops),
        (Some(3.0), Some(1.0))
    );
    assert!(customers.actual_time.is_some(), "{customers:?}");
    let orders = reading(&root, "o").expect("reads orders");
    assert_eq!(orders.index.as_deref(), Some("fk_ord_cust"));
    assert_eq!(orders.loops, Some(3.0));
}

#[tokio::test]
async fn analyzing_a_write_runs_it_once() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    let (table, _cleanup) = table_name("analyzed");
    for sql in [
        format!("create table {table} (n int)"),
        format!("insert into {table} values (1)"),
    ] {
        let made = tab.run_statement(&sql, &Default::default()).await;
        made.outcome.unwrap();
    }

    let update = format!("update {table} set n = n + 1");
    let plan = analyzed_plan(Engine::MariaDb, &mut tab, &update)
        .await
        .unwrap();

    let root = plan.tree.unwrap();
    let written = reading(&root, &table).expect("writes the table");
    assert_eq!(written.actual_rows, Some(1.0));
    let read = tab
        .run_statement(&format!("select n from {table}"), &Default::default())
        .await;
    let Ok(ExecOutcome::Rows(set)) = read.outcome else {
        panic!("no rows: {:?}", read.outcome);
    };
    assert_eq!(set.rows, [[Some("2".to_owned())]]);
}

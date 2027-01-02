//! Plan trees from a real SQL Server's `shop` database. Runs when `DF_TEST_MSSQL_PORT` is
//! set, with the variables of the driver's tests.

use df_core::plan::{PlanNode, plan_tree};
use df_core::{CoreError, QueryTab, TxMode, TxState};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, SslMode};

use super::support::{self, catalog_turn};

async fn tab(mode: TxMode) -> Option<QueryTab> {
    let session = support::session().await?;
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::SqlServer,
        host: String::new(),
        host_addr: None,
        port: 0,
        database: String::new(),
        user: None,
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    Some(QueryTab::new(Box::new(session), &config, mode))
}

async fn rows(tab: &mut QueryTab, sql: &str) -> Vec<Row> {
    match tab.run_statement(sql, &Default::default()).await.outcome {
        Ok(ExecOutcome::Rows(set)) => set.rows,
        Ok(ExecOutcome::Command { .. }) => Vec::new(),
        Err(e) => panic!("`{sql}` failed: {e}"),
    }
}

/// A table of the session's own, holding the row 1, gone when the session closes.
async fn scratch(tab: &mut QueryTab) {
    rows(tab, "create table #df_plan (n int primary key)").await;
    rows(tab, "insert into #df_plan values (1)").await;
}

async fn assert_untouched(tab: &mut QueryTab) {
    assert_eq!(
        rows(tab, "select n from #df_plan").await,
        [[Some("1".to_owned())]]
    );
}

async fn tree(tab: &mut QueryTab, statement: &str) -> Result<PlanNode, CoreError> {
    plan_tree(Engine::SqlServer, tab, statement).await
}

#[tokio::test]
async fn a_top_n_reads_as_a_tree_under_the_select() {
    let _turn = catalog_turn().await;
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    let statement = "select top 3 name, create_date from sys.tables order by name";
    tab.take_sent();

    let plan = tree(&mut tab, statement).await.unwrap();

    assert_eq!(plan.node_type, "SELECT");
    assert_eq!(plan.children[0].node_type, "Sort");
    assert!(plan.children[0].total_cost.is_some(), "{plan:#?}");
    assert_eq!(plan.children[0].startup_cost, None);
    let sent = tab.take_sent();
    assert_eq!(
        sent,
        [
            "set showplan_xml on",
            // The driver asks for a count after it, which under showplan is not run.
            "select rowcount_big()",
            statement,
            "set showplan_xml off",
            "select rowcount_big()",
        ]
    );
}

#[tokio::test]
async fn explaining_a_write_changes_nothing_and_the_session_runs_again() {
    let _turn = catalog_turn().await;
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    scratch(&mut tab).await;

    for write in [
        "insert into #df_plan values (2)",
        "update #df_plan set n = 3",
        "delete from #df_plan",
        "drop table #df_plan",
        "set rowcount 1",
    ] {
        tree(&mut tab, write)
            .await
            .unwrap_or_else(|e| panic!("`{write}`: {e}"));
    }

    assert_untouched(&mut tab).await;
}

#[tokio::test]
async fn the_session_runs_statements_again_after_a_failed_explain() {
    let _turn = catalog_turn().await;
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    scratch(&mut tab).await;

    let failed = tree(&mut tab, "select * from df_no_such_table").await;

    let code = failed
        .as_ref()
        .err()
        .and_then(CoreError::driver_error)
        .and_then(|e| e.code.as_deref());
    assert_eq!(code, Some("208"), "{failed:?}");
    assert_untouched(&mut tab).await;
}

#[tokio::test]
async fn in_manual_mode_the_transaction_is_really_open() {
    let _turn = catalog_turn().await;
    let Some(mut tab) = tab(TxMode::Manual).await else {
        return;
    };

    tree(&mut tab, "select 1").await.unwrap();

    assert_eq!(tab.tx_state(), TxState::InTransaction);
    let open = rows(&mut tab, "select @@trancount").await;
    assert_eq!(open, [[Some("1".to_owned())]]);
}

#[tokio::test]
async fn what_cannot_be_explained_is_refused_before_anything_is_sent() {
    let _turn = catalog_turn().await;
    let Some(mut tab) = tab(TxMode::Auto).await else {
        return;
    };
    tab.take_sent();

    for statement in ["select 1; select 2", "commit"] {
        assert!(tree(&mut tab, statement).await.is_err(), "{statement}");
    }

    assert_eq!(tab.take_sent(), Vec::<String>::new());
}

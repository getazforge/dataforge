//! Raw plans and plan trees from a real MySQL server's `shop` database. Runs when `DF_TEST_MYSQL_PORT`
//! is set; see `df-driver-mysql/tests/it/mysql/driver.rs` for the variables.

use df_core::plan::{PlanNode, analyzed_plan, plan_tree, raw_plan};
use df_core::{CoreError, QueryTab, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, SslMode};
use df_driver_mysql::connect;
use df_sql::explain::ExplainOptions;

use super::turn::shared_turn;

async fn tab() -> Option<QueryTab> {
    let Ok(port) = std::env::var("DF_TEST_MYSQL_PORT") else {
        eprintln!("DF_TEST_MYSQL_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::MySql,
        host: var("DF_TEST_MYSQL_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_MYSQL_PORT is a port number"),
        database: var("DF_TEST_MYSQL_DB", "shop"),
        user: Some(var("DF_TEST_MYSQL_USER", "root")),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let password = var("DF_TEST_MYSQL_PASSWORD", "root");
    let session = connect(&config, Some(&password)).await.expect("connects");
    Some(QueryTab::new(Box::new(session), &config, TxMode::Auto))
}

async fn plan(tab: &mut QueryTab, statement: &str) -> Result<String, CoreError> {
    raw_plan(Engine::MySql, tab, statement, ExplainOptions::default()).await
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
    rows(
        tab,
        "create temporary table df_plan_scratch (n int primary key)",
    )
    .await;
    rows(tab, "insert into df_plan_scratch values (1)").await;
}

async fn assert_untouched(tab: &mut QueryTab) {
    let left = rows(tab, "select n from df_plan_scratch").await;
    assert_eq!(left, [[Some("1".to_owned())]]);
}

async fn tree(tab: &mut QueryTab, statement: &str) -> Result<PlanNode, CoreError> {
    plan_tree(Engine::MySql, tab, statement).await
}

fn uses(node: &PlanNode, index: &str) -> bool {
    node.index.as_deref() == Some(index) || node.children.iter().any(|c| uses(c, index))
}

async fn json_version(tab: &mut QueryTab) -> String {
    let found = rows(tab, "select @@session.explain_json_format_version").await;
    found[0][0].clone().expect("the variable has a value")
}

#[tokio::test]
async fn a_join_reads_as_a_tree_and_leaves_the_session_as_it_was() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    let join = "select * from customers c join orders o on o.customer_id = c.id \
                where c.id between 1 and 3";
    let before = json_version(&mut tab).await;
    tab.take_sent();

    let plan = tree(&mut tab, join).await.unwrap();

    assert!(uses(&plan, "fk_ord_cust"), "{plan:#?}");
    assert_eq!(
        tab.take_sent(),
        [
            "select @@session.explain_json_format_version".to_owned(),
            "set session explain_json_format_version = 2".to_owned(),
            format!("explain format=json {join}"),
            format!("set session explain_json_format_version = {before}"),
        ]
    );
    assert_eq!(json_version(&mut tab).await, before);
}

#[tokio::test]
async fn an_analyzed_join_has_its_real_rows_and_is_sent_once() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    let join = "select * from customers c join orders o on o.customer_id = c.id \
                where c.id between 1 and 3";
    let before = json_version(&mut tab).await;
    tab.take_sent();

    let analyzed = analyzed_plan(Engine::MySql, &mut tab, join).await;

    let root = analyzed.unwrap().tree.unwrap();
    let customers = &root.children[0];
    assert_eq!(
        (customers.actual_rows, customers.loops),
        (Some(3.0), Some(1.0))
    );
    assert!(root.actual_time > Some(0.0), "{root:?}");
    assert_eq!(root.children[1].loops, Some(3.0));
    let sent = tab.take_sent();
    let runs = sent.iter().filter(|sql| sql.contains("join")).count();
    assert_eq!(runs, 1, "{sent:?}");
    assert_eq!(json_version(&mut tab).await, before);
}

#[tokio::test]
async fn the_session_gets_its_json_version_back_when_the_explain_fails() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    for version in ["1", "2"] {
        rows(
            &mut tab,
            &format!("set session explain_json_format_version = {version}"),
        )
        .await;

        let failed = tree(&mut tab, "select * from df_no_such_table").await;

        let code = failed
            .as_ref()
            .err()
            .and_then(CoreError::driver_error)
            .and_then(|e| e.code.as_deref());
        assert_eq!(code, Some("1146"), "{failed:?}");
        assert_eq!(json_version(&mut tab).await, version);
    }
}

#[tokio::test]
async fn asking_for_the_tree_of_a_delete_changes_nothing() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    // From one table MySQL has no plan tree to give; from a join it has.
    let single = tree(&mut tab, "delete from df_plan_scratch").await;
    let joined = tree(
        &mut tab,
        "delete s from df_plan_scratch s join orders o on o.id = s.n",
    )
    .await;

    assert!(
        matches!(single, Err(CoreError::UnexpectedResult(_))),
        "{single:?}"
    );
    assert!(!joined.unwrap().children.is_empty());
    assert_untouched(&mut tab).await;
}

#[tokio::test]
async fn a_second_statement_is_refused_before_the_session_is_touched() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    tab.take_sent();

    let refused = tree(&mut tab, "select 1; select 2").await;

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(tab.take_sent(), Vec::<String>::new());
}

#[tokio::test]
async fn a_join_names_its_index_in_the_servers_own_text() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    let join = "select * from customers c join orders o on o.customer_id = c.id \
                where c.id between 1 and 3;";

    let text = plan(&mut tab, join).await.unwrap();

    assert!(text.contains("using fk_ord_cust"), "{text}");
    assert!(text.lines().count() > 1, "{text}");
    let server = rows(&mut tab, &format!("explain format=tree {join}")).await;
    assert_eq!(server, [[Some(text)]]);
}

#[tokio::test]
async fn explaining_a_write_changes_nothing() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    for write in [
        "insert into df_plan_scratch values (2)",
        "insert into df_plan_scratch select id from orders limit 3",
        "delete from df_plan_scratch",
    ] {
        plan(&mut tab, write).await.unwrap();
    }

    assert_untouched(&mut tab).await;
}

#[tokio::test]
async fn a_selection_starting_with_analyze_is_not_executed() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    for statement in [
        "analyze delete from df_plan_scratch",
        "analyze format=tree delete from df_plan_scratch",
        "/*! analyze */ delete from df_plan_scratch",
    ] {
        let refused = plan(&mut tab, statement).await;
        assert!(refused.is_err(), "{statement}: {refused:?}");
    }

    assert_untouched(&mut tab).await;
}

#[tokio::test]
async fn a_second_statement_is_refused_and_not_run() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    let refused = plan(&mut tab, "select 1; delete from df_plan_scratch").await;

    let message = refused.expect_err("refused").to_string();
    assert_eq!(message, "explain takes one statement: select only one");
    assert_untouched(&mut tab).await;
}

/// Each of these is one statement to a reader of PostgreSQL, and two in MySQL's dialect.
#[tokio::test]
async fn a_second_statement_only_mysql_sees_is_refused() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    for hidden in [
        r"select 'a\''; delete from df_plan_scratch",
        "select 1 as `'`; delete from df_plan_scratch",
        "select 1 # '\n; delete from df_plan_scratch",
    ] {
        assert_eq!(df_sql::split(hidden).len(), 1, "{hidden}");

        let refused = plan(&mut tab, hidden).await;

        let message = refused.expect_err(hidden).to_string();
        assert_eq!(message, "explain takes one statement: select only one");
    }

    assert_untouched(&mut tab).await;
}

/// The server runs what a version comment holds, and the splitter reads a comment. The
/// server prepares the text, and a prepared statement cannot hold a second one.
#[tokio::test]
async fn a_second_statement_the_splitter_cannot_see_is_refused_by_the_server() {
    let _turn = shared_turn().await;
    let Some(mut tab) = tab().await else {
        return;
    };
    scratch(&mut tab).await;

    let hidden = "select 1 /*!; delete from df_plan_scratch */";
    let refused = plan(&mut tab, hidden).await;

    let code = refused
        .as_ref()
        .err()
        .and_then(CoreError::driver_error)
        .and_then(|e| e.code.as_deref());
    assert_eq!(code, Some("1064"), "{refused:?}");
    assert_untouched(&mut tab).await;
}

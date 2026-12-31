//! What a tab's transaction is after a commit that fails, or that cannot be made.

use df_driver_api::Engine;

use super::scripted::{scripted_tab, tab_reporting};
use super::{CloseAnswer, CloseOutcome, ParamValues, QueryTab, ScriptMode, TxEnd, TxMode, TxState};
use crate::CoreError;

/// Each engine, and the transaction its tab holds after a failed commit.
const ENGINES: [(Engine, TxState); 2] = [
    (Engine::Postgres, TxState::Idle),
    (Engine::Sqlite, TxState::InTransaction),
];

async fn run(tab: &mut QueryTab, sql: &str) -> bool {
    let result = tab.run_statement(sql, &ParamValues::new()).await;
    result.outcome.is_ok()
}

#[tokio::test]
async fn a_failed_commit_leaves_what_the_engine_leaves() {
    for (engine, after) in ENGINES {
        let mut tab = scripted_tab(engine, TxMode::Manual, &["commit"]);
        run(&mut tab, "insert").await;

        assert!(tab.commit().await.is_err(), "{engine}");
        assert_eq!(tab.tx_state(), after, "{engine}");

        // The next statement begins again only where the transaction ended.
        tab.take_sent();
        run(&mut tab, "insert").await;
        let begins = tab.take_sent().iter().any(|sql| sql == "begin");
        assert_eq!(begins, after == TxState::Idle, "{engine}");
    }
}

#[tokio::test]
async fn a_typed_commit_that_fails_follows_the_same_rule() {
    for (engine, after) in ENGINES {
        for sql in ["commit", "end", "commit and chain"] {
            let mut tab = scripted_tab(
                engine,
                TxMode::Manual,
                &["commit", "end", "commit and chain"],
            );
            run(&mut tab, "insert").await;

            assert!(!run(&mut tab, sql).await);
            assert_eq!(tab.tx_state(), after, "{engine}: {sql}");
        }
    }
}

#[tokio::test]
async fn a_chained_rollback_leaves_a_transaction_even_after_a_failure() {
    for engine in [Engine::Postgres, Engine::MySql] {
        let mut tab = scripted_tab(engine, TxMode::Manual, &["nope"]);
        run(&mut tab, "rollback and chain").await;
        assert_eq!(tab.take_sent(), ["begin", "rollback and chain"], "{engine}");
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{engine}");

        run(&mut tab, "nope").await;
        run(&mut tab, "rollback and chain").await;
        assert_eq!(tab.tx_state(), TxState::InTransaction, "{engine}");
    }
}

#[tokio::test]
async fn a_failed_commit_tran_leaves_what_sql_server_says() {
    let cases = [("0", TxState::Idle), ("1", TxState::InTransaction)];
    for (reported, expected) in cases {
        let mut tab = tab_reporting(TxMode::Manual, reported, &["commit tran @nope"]);
        run(&mut tab, "insert").await;

        assert!(!run(&mut tab, "commit tran @nope").await);
        assert_eq!(tab.tx_state(), expected, "{reported}");
    }
}

#[tokio::test]
async fn a_commit_the_server_cannot_parse_leaves_the_transaction_failed() {
    let mut tab = scripted_tab(Engine::Postgres, TxMode::Manual, &["commit garbage"]);
    run(&mut tab, "insert").await;
    run(&mut tab, "commit garbage").await;
    assert_eq!(tab.tx_state(), TxState::Failed);
}

#[tokio::test]
async fn a_failed_transaction_is_only_rolled_back() {
    for (engine, _) in ENGINES {
        let mut tab = scripted_tab(engine, TxMode::Manual, &["nope"]);
        run(&mut tab, "nope").await;
        tab.take_sent();

        let refused = tab.commit().await;
        assert!(matches!(refused, Err(CoreError::TransactionFailed)));
        let refused = tab.close(Some(CloseAnswer::Commit)).await;
        assert!(matches!(refused, Err(CoreError::TransactionFailed)));
        assert_eq!(tab.tx_state(), TxState::Failed, "{engine}");
        assert!(tab.take_sent().is_empty(), "{engine}");

        // Typed, it is sent, and the server's answer is the result.
        assert!(run(&mut tab, "commit").await);
        assert_eq!(tab.tx_state(), TxState::Idle, "{engine}");
    }
}

#[tokio::test]
async fn a_script_in_one_transaction_leaves_none_when_its_commit_fails() {
    for (engine, _) in ENGINES {
        let mut tab = scripted_tab(engine, TxMode::Auto, &["commit"]);
        let run = tab
            .run_script("insert", ScriptMode::SingleTransaction)
            .await;
        assert!(matches!(run.transaction, Some(TxEnd::Failed(_))));
        assert_eq!(tab.tx_state(), TxState::Idle, "{engine}");
    }
}

#[tokio::test]
async fn opens_and_rolls_back_in_the_engine_syntax() {
    let cases = [
        (Engine::Postgres, "begin", "rollback"),
        (
            Engine::SqlServer,
            "begin transaction",
            "if @@trancount > 0 rollback",
        ),
    ];
    for (engine, begin, rollback) in cases {
        let mut tab = scripted_tab(engine, TxMode::Manual, &[]);
        run(&mut tab, "delete from t").await;
        tab.rollback().await.expect("rolls back");
        assert_eq!(tab.take_sent(), [begin, "delete from t", rollback]);
    }
}

/// SQL Server ends an uncommittable transaction with the batch, so no live test can
/// leave one open.
#[tokio::test]
async fn takes_the_servers_word_for_a_transaction_after_a_failure() {
    let cases = [
        ("0", TxState::Idle),
        ("1", TxState::InTransaction),
        ("-1", TxState::Failed),
    ];
    for (reported, expected) in cases {
        let mut tab = tab_reporting(TxMode::Manual, reported, &["nope"]);
        let result = tab.run_statement("nope", &ParamValues::new()).await;

        let rolled_back = matches!(result.outcome, Err(CoreError::RolledBackByServer(_)));
        assert_eq!(rolled_back, expected == TxState::Idle, "{reported}");
        assert_eq!(tab.tx_state(), expected, "{reported}");
        assert_eq!(
            tab.take_sent(),
            ["begin transaction", "nope", "select xact_state()"]
        );
        let committed = tab.commit().await;
        assert_eq!(
            committed.is_err(),
            expected == TxState::Failed,
            "{reported}"
        );
    }
}

#[tokio::test]
async fn a_failure_with_no_transaction_known_shows_the_one_the_server_holds() {
    let cases = [
        ("0", TxState::Idle),
        ("1", TxState::InTransaction),
        ("-1", TxState::Failed),
    ];
    for (reported, expected) in cases {
        let mut tab = tab_reporting(TxMode::Auto, reported, &["nope"]);
        let result = tab.run_statement("nope", &ParamValues::new()).await;

        // Nothing the tab knew of was rolled back: the server's error stands.
        assert!(matches!(result.outcome, Err(CoreError::Driver(_))));
        assert_eq!(tab.tx_state(), expected, "{reported}");
        assert_eq!(tab.take_sent(), ["nope", "select xact_state()"]);
    }
}

#[tokio::test]
async fn a_tsql_rollback_ends_what_the_server_says_it_ended() {
    let cases = [("0", TxState::Idle), ("1", TxState::InTransaction)];
    for (reported, expected) in cases {
        let mut tab = tab_reporting(TxMode::Manual, reported, &[]);
        assert!(run(&mut tab, "insert").await);

        assert!(run(&mut tab, "rollback tran a").await);
        assert_eq!(tab.tx_state(), expected, "{reported}");
        assert_eq!(
            tab.take_sent(),
            [
                "begin transaction",
                "insert",
                "rollback tran a",
                "select xact_state()"
            ]
        );
    }
}

#[tokio::test]
async fn a_tsql_commit_ends_what_the_server_says_it_ended() {
    let cases = [("0", TxState::Idle), ("1", TxState::InTransaction)];
    for (reported, expected) in cases {
        for sql in ["commit", "commit tran", "commit transaction a"] {
            let mut tab = tab_reporting(TxMode::Manual, reported, &[]);
            assert!(run(&mut tab, "insert").await);
            tab.take_sent();

            assert!(run(&mut tab, sql).await);
            assert_eq!(tab.tx_state(), expected, "{reported}: {sql}");
            assert_eq!(tab.take_sent(), [sql, "select xact_state()"]);
        }

        let mut tab = tab_reporting(TxMode::Manual, reported, &[]);
        assert!(run(&mut tab, "insert").await);
        tab.take_sent();

        tab.commit().await.expect("commits");
        assert_eq!(tab.tx_state(), expected, "{reported}: button");
        assert_eq!(tab.take_sent(), ["commit", "select xact_state()"]);
    }
}

#[tokio::test]
async fn closing_with_commit_stays_open_while_the_server_holds_a_transaction() {
    let cases = [("0", true), ("1", false)];
    for (reported, closes) in cases {
        let mut tab = tab_reporting(TxMode::Manual, reported, &[]);
        assert!(run(&mut tab, "insert").await);

        let outcome = tab.close(Some(CloseAnswer::Commit)).await.expect("commits");
        assert_eq!(outcome == CloseOutcome::Closed, closes, "{reported}");
    }
}

#[tokio::test]
async fn a_script_that_leaves_a_nested_transaction_stores_nothing() {
    let mut tab = tab_reporting(TxMode::Auto, "1", &[]);
    let run = tab
        .run_script("begin transaction", ScriptMode::SingleTransaction)
        .await;
    assert!(matches!(run.transaction, Some(TxEnd::Failed(_))));
    assert_eq!(tab.tx_state(), TxState::Idle);
    assert_eq!(
        tab.take_sent().last().map(String::as_str),
        Some("if @@trancount > 0 rollback")
    );
}

#[tokio::test]
async fn a_statement_that_ends_the_transaction_from_inside_is_asked_about() {
    let cases = [("0", TxState::Idle), ("1", TxState::InTransaction)];
    for (reported, expected) in cases {
        let mut tab = tab_reporting(TxMode::Manual, reported, &[]);
        assert!(run(&mut tab, "insert").await);
        tab.take_sent();

        assert!(run(&mut tab, "if 1 = 1 commit").await);
        assert_eq!(tab.tx_state(), expected, "{reported}");
        assert_eq!(tab.take_sent(), ["if 1 = 1 commit", "select xact_state()"]);
    }
}

/// Error 266 follows a commit as well as a rollback.
#[tokio::test]
async fn a_count_mismatch_is_not_reported_as_a_rollback() {
    let mut tab = tab_reporting(TxMode::Manual, "0", &["exec p"]);
    assert!(run(&mut tab, "insert").await);

    let result = tab.run_statement("exec p", &ParamValues::new()).await;
    assert!(matches!(result.outcome, Err(CoreError::Driver(_))));
    assert_eq!(tab.tx_state(), TxState::Idle);
}

#[tokio::test]
async fn a_script_stops_where_a_statement_ends_its_transaction() {
    let cases: [(&str, &[&str]); 2] = [
        ("if 1 = 1 commit; insert", &[]),
        ("exec p; insert", &["exec p"]),
    ];
    for (script, failing) in cases {
        let mut tab = tab_reporting(TxMode::Auto, "0", failing);
        let run = tab.run_script(script, ScriptMode::SingleTransaction).await;

        assert_eq!(run.not_run, 1, "{script}");
        assert!(matches!(run.transaction, Some(TxEnd::Failed(_))));
        assert_eq!(
            run.summary().last().map(String::as_str),
            Some("a statement ended the script's transaction: check what was stored"),
        );
        assert!(!tab.take_sent().iter().any(|sql| sql == "insert"));
    }
}

#[tokio::test]
async fn a_batch_that_ends_the_transaction_last_is_warned_about() {
    for script in ["insert; if 1 = 1 commit", "insert; exec p"] {
        let mut tab = tab_reporting(TxMode::Auto, "0", &[]);
        let run = tab.run_script(script, ScriptMode::SingleTransaction).await;

        assert_eq!(run.not_run, 0, "{script}");
        assert!(matches!(run.transaction, Some(TxEnd::Failed(_))), "{run:?}");
    }
}

#[tokio::test]
async fn other_engines_are_not_asked_about_their_transaction() {
    for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
        let mut tab = scripted_tab(engine, TxMode::Auto, &["nope"]);
        run(&mut tab, "nope").await;
        run(&mut tab, "rollback").await;
        run(&mut tab, "commit").await;
        run(&mut tab, "exec p").await;
        assert_eq!(
            tab.take_sent(),
            ["nope", "rollback", "commit", "exec p"],
            "{engine}"
        );

        run(&mut tab, "begin").await;
        tab.commit().await.expect("commits");
        assert_eq!(tab.take_sent(), ["begin", "commit"], "{engine}");
    }
}

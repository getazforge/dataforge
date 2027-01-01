//! A PostgreSQL transaction a statement failed in, taken back to a savepoint. The tests
//! run when `DF_TEST_PG_PORT` is set.

use df_core::{OnError, ParamValues, QueryTab, ScriptMode, TxMode, TxState};

use crate::failed_commit::{pg, pg_config};

#[tokio::test]
async fn postgres_rolls_back_to_a_savepoint_and_goes_on() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let mut tab = QueryTab::new(pg(&config, &password).await, &config, TxMode::Auto);
    let params = ParamValues::new();
    let opening = ["begin", "savepoint s", "select 1/0"];

    for back in [
        "rollback to savepoint s",
        "rollback to s",
        "rollback transaction to savepoint s",
    ] {
        for sql in opening {
            tab.run_statement(sql, &params).await;
        }
        assert_eq!(tab.tx_state(), TxState::Failed, "{back}");

        // One the server refuses changes nothing.
        let refused = tab.run_statement("rollback to nowhere", &params).await;
        assert!(refused.outcome.is_err(), "{back}: {refused:?}");
        assert_eq!(tab.tx_state(), TxState::Failed, "{back}");

        for sql in [back, "select 1"] {
            let result = tab.run_statement(sql, &params).await;
            assert!(result.outcome.is_ok(), "{back}: {result:?}");
            assert_eq!(tab.tx_state(), TxState::InTransaction, "{back}");
        }
        tab.commit().await.expect(back);
        assert_eq!(tab.tx_state(), TxState::Idle, "{back}");
    }

    let script = format!("{}; rollback to savepoint s; select 1;", opening.join("; "));
    let mode = ScriptMode::PerStatement(OnError::Continue);
    let run = tab.run_script(&script, mode).await;
    assert_eq!(run.failed(), 1, "{run:?}");
    assert_eq!(tab.tx_state(), TxState::InTransaction);
    let run = tab.run_script("commit;", mode).await;
    assert_eq!(run.failed(), 0, "{run:?}");
    assert_eq!(tab.tx_state(), TxState::Idle);
}

//! A script in one transaction that writes its own transaction control.

use df_driver_api::Engine;

use super::scripted::{scripted_tab, tab_reporting};
use super::{QueryTab, ScriptMode, ScriptRun, TxEnd, TxMode};

const ENGINES: [Engine; 4] = [
    Engine::Postgres,
    Engine::MySql,
    Engine::Sqlite,
    Engine::SqlServer,
];

/// A tab whose SQL Server, once asked, reports no transaction left.
fn tab(engine: Engine, failing: &'static [&'static str]) -> QueryTab {
    match engine {
        Engine::SqlServer => tab_reporting(TxMode::Auto, "0", failing),
        _ => scripted_tab(engine, TxMode::Auto, failing),
    }
}

async fn run(tab: &mut QueryTab, script: &str) -> ScriptRun {
    tab.run_script(script, ScriptMode::SingleTransaction).await
}

fn assert_ended_early(run: &ScriptRun, not_run: usize, what: &str) {
    assert_eq!(run.not_run, not_run, "{what}");
    assert!(matches!(run.transaction, Some(TxEnd::Failed(_))), "{what}");
    assert_eq!(
        run.summary().last().map(String::as_str),
        Some("a statement ended the script's transaction: check what was stored"),
        "{what}"
    );
}

#[tokio::test]
async fn a_commit_or_rollback_in_the_script_stops_it() {
    for engine in ENGINES {
        for end in ["commit", "rollback"] {
            let mut tab = tab(engine, &[]);
            let run = run(&mut tab, &format!("first; {end}; second")).await;

            let what = format!("{engine}: {end}");
            assert_ended_early(&run, 1, &what);
            assert!(!tab.tx_state().is_open(), "{what}");
            // Nothing follows the script's own statement but what the tab already asks.
            let sent = tab.take_sent();
            let after: &[&str] = match engine {
                Engine::SqlServer => &["first", end, "select xact_state()"],
                _ => &["first", end],
            };
            assert_eq!(sent[1..], *after, "{what}");
        }
    }
}

#[tokio::test]
async fn a_script_that_ends_with_its_own_commit_is_committed_by_the_script() {
    for engine in ENGINES {
        for end in ["commit", "COMMIT work;\n-- done\n;", "commit and no chain"] {
            let mut tab = tab(engine, &[]);
            let run = run(&mut tab, &format!("first; {end}")).await;

            let what = format!("{engine}: {end}");
            assert!(
                matches!(run.transaction, Some(TxEnd::CommittedByScript)),
                "{what}: {run:?}"
            );
            assert!(run.first_error().is_none(), "{what}");
            assert_eq!(
                run.summary().last().map(String::as_str),
                Some("committed by the script"),
                "{what}"
            );
            assert!(!tab.tx_state().is_open(), "{what}");
        }
    }
}

#[tokio::test]
async fn a_script_that_ends_with_another_end_of_its_transaction_is_warned_about() {
    for engine in ENGINES {
        // The comment hides `and chain` from what tells whether the transaction stays.
        let end = "commit and /* */ chain";
        let mut tab = tab(engine, &[]);
        let run = run(&mut tab, &format!("first; {end}")).await;
        assert_ended_early(&run, 0, &format!("{engine}: {end}"));
    }
}

fn assert_rolled_back(run: &ScriptRun, line: &str, what: &str) {
    assert!(
        matches!(run.transaction, Some(TxEnd::RolledBack)),
        "{what}: {run:?}"
    );
    assert_eq!(
        run.summary().last().map(String::as_str),
        Some(line),
        "{what}"
    );
}

#[tokio::test]
async fn a_script_that_ends_with_its_own_rollback_is_rolled_back() {
    for engine in ENGINES {
        for end in ["rollback", "ROLLBACK work;\n-- done\n;"] {
            let mut tab = tab(engine, &[]);
            let run = run(&mut tab, &format!("first; {end}")).await;

            let what = format!("{engine}: {end}");
            assert_rolled_back(&run, "rolled back: 0 statements stored", &what);
            assert!(run.first_error().is_none(), "{what}");
            assert!(!tab.tx_state().is_open(), "{what}");
        }
    }
}

#[tokio::test]
async fn a_failure_after_commit_and_chain_says_what_was_stored() {
    let cases = [
        (
            "first; commit and chain; bad",
            "rolled back after the last commit: 1 statement stored",
        ),
        (
            "first; commit and chain; second; commit and chain; bad",
            "rolled back after the last commit: 2 statements stored",
        ),
        ("bad; commit and chain", "rolled back: 0 statements stored"),
    ];
    for engine in [Engine::Postgres, Engine::MySql] {
        for (script, line) in cases {
            let mut tab = scripted_tab(engine, TxMode::Auto, &["bad"]);
            let run = run(&mut tab, script).await;

            assert_rolled_back(&run, line, &format!("{engine}: {script}"));
        }
    }
}

#[tokio::test]
async fn a_failed_last_commit_says_what_the_chained_one_stored() {
    let mut tab = scripted_tab(Engine::Postgres, TxMode::Auto, &["commit"]);
    let run = run(&mut tab, "first; commit and chain; second").await;

    let line = run.summary().pop().unwrap_or_default();
    assert!(
        line.starts_with("transaction failed after the last commit, 1 statement stored: "),
        "{line}"
    );
}

#[tokio::test]
async fn a_script_that_ends_with_rollback_and_chain_is_rolled_back() {
    for engine in [Engine::Postgres, Engine::MySql] {
        for mode in [TxMode::Auto, TxMode::Manual] {
            let mut tab = scripted_tab(engine, mode, &[]);
            let run = run(&mut tab, "first; rollback and chain").await;

            assert!(
                matches!(run.transaction, Some(TxEnd::RolledBack)),
                "{engine}: {run:?}"
            );
            assert!(!tab.tx_state().is_open(), "{engine}");
            assert_eq!(
                tab.take_sent(),
                ["begin", "first", "rollback and chain", "rollback"],
                "{engine}"
            );
        }
    }
}

/// Before the end the rest would run in the chained transaction, and after a
/// `commit and chain` something was stored.
#[tokio::test]
async fn a_rollback_and_chain_that_is_not_the_whole_story_is_warned_about() {
    for engine in [Engine::Postgres, Engine::MySql] {
        for (script, not_run) in [
            ("first; rollback and chain; second", 1),
            ("first; commit and chain; rollback and chain", 0),
            ("first; commit and chain; rollback", 0),
        ] {
            let mut tab = scripted_tab(engine, TxMode::Auto, &[]);
            let run = run(&mut tab, script).await;

            assert_ended_early(&run, not_run, &format!("{engine}: {script}"));
            assert!(!tab.tx_state().is_open(), "{engine}: {script}");
        }
    }
}

#[tokio::test]
async fn a_tsql_script_that_ends_with_commit_tran_is_committed_by_the_script() {
    for end in ["commit tran", "commit transaction [the load]"] {
        let mut tab = tab(Engine::SqlServer, &[]);
        let run = run(&mut tab, &format!("first; {end}")).await;

        assert!(
            matches!(run.transaction, Some(TxEnd::CommittedByScript)),
            "{end}: {run:?}"
        );
    }
}

#[tokio::test]
async fn a_script_without_transaction_control_sends_only_its_own() {
    for engine in ENGINES {
        let mut tab = tab(engine, &[]);
        let run = run(&mut tab, "first; second").await;

        assert!(
            matches!(run.transaction, Some(TxEnd::Committed)),
            "{engine}"
        );
        let expected: &[&str] = match engine {
            Engine::SqlServer => &[
                "begin transaction",
                "first",
                "second",
                "commit",
                "select xact_state()",
            ],
            _ => &["begin", "first", "second", "commit"],
        };
        assert_eq!(tab.take_sent(), expected, "{engine}");
    }
}

#[tokio::test]
async fn a_commit_that_fails_is_not_one_that_ended_the_script() {
    for engine in ENGINES {
        for (script, not_run) in [("first; commit work; second", 1), ("first; commit work", 0)] {
            // SQL Server says the transaction survived.
            let mut tab = match engine {
                Engine::SqlServer => tab_reporting(TxMode::Auto, "1", &["commit work"]),
                _ => scripted_tab(engine, TxMode::Auto, &["commit work"]),
            };
            let run = run(&mut tab, script).await;

            assert_eq!(run.not_run, not_run, "{engine}: {script}");
            assert!(
                matches!(run.transaction, Some(TxEnd::RolledBack)),
                "{engine}: {run:?}"
            );
        }
    }
}

/// The server only knows whether these left the script's transaction open.
#[tokio::test]
async fn a_tsql_commit_or_rollback_that_leaves_the_transaction_goes_on() {
    for sql in [
        "commit tran",
        "rollback tran point",
        "save transaction point",
    ] {
        let mut tab = tab_reporting(TxMode::Auto, "1", &[]);
        let run = run(&mut tab, &format!("{sql}; second")).await;

        assert_eq!(run.not_run, 0, "{sql}");
        assert_eq!(run.succeeded(), 2, "{sql}");
    }
}

/// PostgreSQL ignores it with a warning and MySQL commits and begins again: the tab is
/// left in a transaction. SQLite refuses it, which stops the script as any failure does.
#[tokio::test]
async fn a_begin_in_the_script_does_not_stop_it() {
    for engine in [Engine::Postgres, Engine::MySql] {
        let mut tab = scripted_tab(engine, TxMode::Auto, &[]);
        let run = run(&mut tab, "first; start transaction; second").await;

        assert!(
            matches!(run.transaction, Some(TxEnd::Committed)),
            "{engine}"
        );
        assert_eq!(run.succeeded(), 3, "{engine}");
    }
}

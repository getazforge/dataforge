//! Reading rows: filters, navigation and reads that fail.

use super::*;
use crate::{CoreError, TxMode, TxState};

#[tokio::test]
async fn a_rejected_filter_leaves_the_grid_as_it_was() {
    let mut grid = keyed(1).await;
    grid.apply("id > 0", "label").await.unwrap();
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    let window = grid.window().clone();
    let shown = grid.shown_query().to_owned();
    let pending = grid.pending().to_vec();
    grid.take_sent();

    let rejected = grid.apply(REJECTED, "id desc").await.unwrap_err();
    assert!(matches!(rejected, CoreError::Driver(_)));
    assert_eq!(
        grid.take_sent(),
        ["select * from s.t where no_such_column = 1 order by id desc limit 11"]
    );
    assert_eq!((grid.filter(), grid.order()), ("id > 0", "label"));
    assert_eq!(grid.shown_query(), shown);
    assert_eq!(grid.window(), &window);
    assert_eq!(grid.pending(), pending);

    grid.goto_row(1).await.unwrap();
    // The scripted rows are not a count; only the statement matters here.
    let _ = grid.count().await;
    assert_eq!(
        grid.take_sent(),
        [
            "select * from s.t where id > 0 order by label limit 11",
            "select count(*) from s.t where id > 0"
        ]
    );
}

#[tokio::test]
async fn following_a_foreign_key_on_mysql_is_refused() {
    let mut grid = keyed(1).await;
    grid.engine = Engine::MySql;
    let session = Box::new(crate::test_session::Scripted::default());
    let refused = grid.open_related(session, 0, "id").await.unwrap_err();
    assert!(matches!(
        refused,
        CoreError::UnsupportedNavigation(Engine::MySql)
    ));
}

/// A SQL Server grid in manual mode, with one change submitted and not committed.
async fn submitted(engine: Engine, xact_state: &'static str) -> TableGrid {
    let mut grid = keyed_reporting(1, xact_state).await;
    grid.engine = engine;
    grid.set_tx_mode(TxMode::Manual);
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    grid.submit().await.unwrap();
    grid.take_sent();
    grid
}

#[tokio::test]
async fn a_failed_read_takes_the_servers_word_for_the_transaction() {
    let cases = [
        ("0", TxState::Idle),
        ("1", TxState::InTransaction),
        ("-1", TxState::Failed),
    ];
    for (reported, expected) in cases {
        let mut grid = submitted(Engine::SqlServer, reported).await;
        let failed = grid.apply(REJECTED, "").await.unwrap_err();

        let lost = expected == TxState::Idle;
        assert_eq!(
            matches!(failed, CoreError::RolledBackByServer(_)),
            lost,
            "{reported}"
        );
        assert_eq!(grid.tx_state(), expected, "{reported}");
        let sent = grid.take_sent();
        assert_eq!(sent[1], "select xact_state()", "{reported}");
        // The rows of a lost transaction are read again.
        assert_eq!(sent.len(), if lost { 3 } else { 2 }, "{reported}");
    }
}

#[tokio::test]
async fn a_failed_read_asks_nothing_without_a_transaction_or_on_other_engines() {
    let mut idle = keyed(1).await;
    idle.engine = Engine::SqlServer;
    assert!(idle.apply(REJECTED, "").await.is_err());
    assert_eq!(idle.take_sent().len(), 1);

    for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
        let mut grid = submitted(engine, "0").await;
        assert!(grid.apply(REJECTED, "").await.is_err());
        assert_eq!(grid.take_sent().len(), 1, "{engine}");
        assert_eq!(grid.tx_state(), TxState::InTransaction, "{engine}");
    }
}

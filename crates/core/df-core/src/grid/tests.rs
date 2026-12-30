//! Editing against a scripted session: what is sent, and what stays pending.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, Column, ColumnInfo, DriverError, Engine, ErrorKind, ExecOutcome, KeyInfo,
    Param, RowSet, RowStream, SchemaObjects, ServerInfo, Session, TableDetails,
};

use super::{Change, TableGrid};
use crate::{CoreError, TxMode, TxState};

/// A WHERE clause the scripted server rejects.
const REJECTED: &str = "no_such_column = 1";

/// Answers every SELECT with `rows`, except one filtered by [`REJECTED`], and every
/// write with `rows_affected`.
#[derive(Debug)]
struct Scripted {
    details: TableDetails,
    rows: RowSet,
    rows_affected: u64,
    /// What `select xact_state()` answers.
    xact_state: &'static str,
    sent: Vec<String>,
}

#[async_trait]
impl Session for Scripted {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        _params: &[Option<df_driver_api::Param>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        let first = sql.split_whitespace().next().unwrap_or_default();
        if sql.contains(REJECTED) {
            return Err(DriverError::new(ErrorKind::Server, "no such column"));
        }
        if sql == "select xact_state()" {
            return Ok(ExecOutcome::Rows(rows(&["state"], &[&[self.xact_state]])));
        }
        Ok(match first {
            "select" => ExecOutcome::Rows(self.rows.clone()),
            "insert" | "update" | "delete" => ExecOutcome::Command {
                rows_affected: self.rows_affected,
            },
            _ => ExecOutcome::Command { rows_affected: 0 },
        })
    }

    async fn scan(&mut self, _sql: &str) -> Result<Box<dyn RowStream + '_>, DriverError> {
        Err(DriverError::new(ErrorKind::Unsupported, "not scripted"))
    }

    async fn list_schemas(&mut self) -> Result<Vec<String>, DriverError> {
        Ok(Vec::new())
    }

    async fn list_schema(&mut self, _schema: &str) -> Result<SchemaObjects, DriverError> {
        Ok(SchemaObjects::default())
    }

    async fn describe_table(&mut self, _: &str, _: &str) -> Result<TableDetails, DriverError> {
        Ok(self.details.clone())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(Inert)
    }

    fn closer(&self) -> Arc<dyn Closer> {
        Arc::new(Inert)
    }

    fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Ok(ServerInfo {
            product: "Scripted".to_owned(),
            version: "0".to_owned(),
        })
    }
}

/// Cancelling and closing do nothing: the scripted session never runs anything.
#[derive(Debug)]
struct Inert;

#[async_trait]
impl Canceller for Inert {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait]
impl Closer for Inert {
    async fn close(&self) {}

    fn is_closed(&self) -> bool {
        false
    }
}

fn column(name: &str, enum_labels: &[&str]) -> ColumnInfo {
    ColumnInfo {
        name: name.to_owned(),
        type_name: "text".to_owned(),
        nullable: true,
        enum_labels: enum_labels.iter().map(|l| (*l).to_owned()).collect(),
    }
}

fn rows(names: &[&str], rows: &[&[&str]]) -> RowSet {
    RowSet {
        columns: names
            .iter()
            .map(|n| Column {
                name: (*n).to_owned(),
                type_name: "text".to_owned(),
            })
            .collect(),
        rows: rows
            .iter()
            .map(|r| r.iter().map(|v| Some((*v).to_owned())).collect())
            .collect(),
        has_more: false,
    }
}

/// `t (id primary key, label, mood enum)` holding ids 1 and 2.
async fn keyed(rows_affected: u64) -> TableGrid {
    keyed_reporting(rows_affected, "1").await
}

/// [`keyed`], on a server that reports `xact_state` when asked for its transaction.
async fn keyed_reporting(rows_affected: u64, xact_state: &'static str) -> TableGrid {
    let details = TableDetails {
        columns: vec![
            column("id", &[]),
            column("label", &[]),
            column("mood", &["sad", "ok"]),
        ],
        keys: vec![KeyInfo {
            name: "t_pkey".into(),
            columns: vec!["id".into()],
            primary: true,
        }],
        ..TableDetails::default()
    };
    let session = Scripted {
        details,
        rows: rows(
            &["id", "label", "mood"],
            &[&["1", "a", "ok"], &["2", "b", "sad"]],
        ),
        rows_affected,
        xact_state,
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), Engine::Postgres, "s", "t", 10)
        .await
        .unwrap();
    grid.take_sent();
    grid
}

#[tokio::test]
async fn edits_of_a_row_merge_and_each_change_reverts_alone() {
    let mut grid = keyed(1).await;
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    grid.edit_cell(0, "mood", None).unwrap();
    grid.edit_cell(0, "label", Some("y".into())).unwrap();
    grid.edit_cell(1, "label", Some("z".into())).unwrap();
    grid.delete_row(1).unwrap();
    let preview = grid.preview();
    assert_eq!(
        preview.iter().map(|d| d.sql.as_str()).collect::<Vec<_>>(),
        [
            "update s.t set label = $1, mood = $2 where id = $3",
            "delete from s.t where id = $1"
        ]
    );
    assert_eq!(
        preview[0].params,
        [
            Some(Param::Text("y".into())),
            None,
            Some(Param::Text("1".into()))
        ]
    );

    assert!(matches!(grid.revert(1), Some(Change::Delete { .. })));
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.revert(5), None);
    assert!(grid.take_sent().is_empty());
}

/// [`keyed`] with a new row, an edit of two cells of the first row and the deletion of
/// the second one pending, in that order, after a submit that failed at the first.
async fn refused_changes() -> TableGrid {
    let mut grid = keyed(0).await;
    grid.insert_row(vec![("label".into(), Some("n".into()))])
        .unwrap();
    grid.edit_cell(0, "label", Some("x".into())).unwrap();
    grid.edit_cell(0, "mood", None).unwrap();
    grid.delete_row(1).unwrap();
    grid.submit().await.unwrap_err();
    assert_eq!(grid.failed_change(), Some(0));
    grid
}

fn statements(grid: &TableGrid) -> Vec<String> {
    grid.preview().into_iter().map(|dml| dml.sql).collect()
}

#[tokio::test]
async fn a_new_row_changes_in_its_place() {
    let mut grid = refused_changes().await;
    let others = grid.pending()[1..].to_vec();

    grid.set_insert_value(0, "mood", Some("ok".into())).unwrap();
    grid.set_insert_value(0, "label", None).unwrap();

    let values = vec![("label".into(), None), ("mood".into(), Some("ok".into()))];
    assert_eq!(grid.pending()[0], Change::Insert { values });
    assert_eq!(grid.pending()[1..], others);
    assert_eq!(grid.failed_change(), None);
}

#[tokio::test]
async fn a_new_row_refuses_a_value_and_other_changes_are_not_new_rows() {
    let mut grid = refused_changes().await;
    let pending = grid.pending().to_vec();

    let refused = grid.set_insert_value(0, "mood", Some("glad".into()));
    assert!(matches!(refused, Err(CoreError::NotAnEnumLabel { .. })));
    let refused = grid.set_insert_value(0, "nope", None);
    assert!(matches!(refused, Err(CoreError::UnknownColumn(_))));
    for index in [1, 2, 9] {
        grid.set_insert_value(index, "label", None).unwrap();
    }

    assert_eq!(grid.pending(), pending);
    assert_eq!(grid.failed_change(), Some(0));
}

#[tokio::test]
async fn an_emptied_cell_of_a_new_document_is_a_field_it_does_not_have() {
    let mut grid = keyed(1).await;
    grid.engine = Engine::MongoDb;
    grid.columns[1].type_name = "string".into();
    grid.insert_row(vec![("label".into(), Some("n".into()))])
        .unwrap();
    grid.set_insert_value(0, "label", None).unwrap();
    assert_eq!(grid.pending(), [Change::Insert { values: Vec::new() }]);
}

#[tokio::test]
async fn a_reverted_cell_leaves_the_other_changes_in_their_place() {
    let mut grid = refused_changes().await;
    let insert = "insert into s.t (label) values ($1)";
    let delete = "delete from s.t where id = $1";
    let pending = grid.pending().to_vec();
    // Neither an unedited cell nor a deleted row has an edit to drop.
    grid.revert_cell(0, "id");
    grid.revert_cell(1, "label");
    assert_eq!(grid.pending(), pending);
    assert_eq!(grid.failed_change(), Some(0));

    grid.revert_cell(0, "label");
    let update = "update s.t set mood = $1 where id = $2";
    assert_eq!(statements(&grid), [insert, update, delete]);
    assert_eq!(grid.failed_change(), None);

    grid.revert_cell(0, "mood");
    assert_eq!(statements(&grid), [insert, delete]);
}

#[tokio::test]
async fn a_reverted_change_clears_the_failed_mark() {
    let mut grid = refused_changes().await;
    grid.revert(9);
    assert_eq!(grid.failed_change(), Some(0));
    grid.revert(1);
    assert_eq!(grid.failed_change(), None);
}

#[tokio::test]
async fn a_value_outside_the_enum_is_refused_before_anything_is_sent() {
    let mut grid = keyed(1).await;
    assert_eq!(
        grid.allowed_values("mood"),
        Some(&["sad".into(), "ok".into()][..])
    );
    assert_eq!(grid.allowed_values("label"), None);
    let refused = grid.edit_cell(0, "mood", Some("glad".into())).unwrap_err();
    assert!(matches!(refused, CoreError::NotAnEnumLabel { .. }));
    assert!(grid.pending().is_empty());
    grid.submit().await.unwrap();
    assert!(grid.take_sent().is_empty());
}

#[tokio::test]
async fn a_change_that_misses_its_row_rolls_everything_back_and_stays_pending() {
    let mut grid = keyed(0).await;
    grid.insert_row(vec![("id".into(), Some("3".into()))])
        .unwrap();
    let failed = grid.submit().await.unwrap_err();
    assert!(matches!(failed, CoreError::RowChanged { rows: 0, .. }));
    assert_eq!(
        grid.take_sent(),
        ["begin", "insert into s.t (id) values ($1)", "rollback"]
    );
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.failed_change(), Some(0));
}

#[tokio::test]
async fn manual_mode_keeps_the_transaction_and_undoes_a_failed_submit_to_a_savepoint() {
    let mut grid = keyed(1).await;
    grid.set_tx_mode(TxMode::Manual);
    grid.delete_row(0).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::InTransaction);
    assert_eq!(
        grid.take_sent()[..2],
        ["begin", "delete from s.t where id = $1"]
    );

    grid.delete_row(1).unwrap();
    grid.submit().await.unwrap();
    assert_eq!(
        grid.take_sent()[..3],
        [
            "savepoint df_submit",
            "delete from s.t where id = $1",
            "release savepoint df_submit"
        ]
    );
    grid.commit().await.unwrap();
    assert_eq!(grid.tx_state(), TxState::Idle);
    assert_eq!(grid.take_sent()[0], "commit");
}

#[tokio::test]
async fn a_keyless_table_edits_by_its_row_locator_or_not_at_all() {
    let details = TableDetails {
        columns: vec![column("label", &[])],
        row_locator: Some("ctid".into()),
        ..TableDetails::default()
    };
    let session = Scripted {
        details: details.clone(),
        rows: rows(&["ctid", "label"], &[&["(0,1)", "dup"], &["(0,2)", "dup"]]),
        rows_affected: 1,
        xact_state: "1",
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), Engine::Postgres, "s", "t", 10)
        .await
        .unwrap();
    assert_eq!(
        grid.take_sent().last().unwrap(),
        "select ctid, * from s.t limit 11"
    );
    assert_eq!(grid.window().columns.len(), 1);
    grid.edit_cell(1, "label", Some("one".into())).unwrap();
    let preview = grid.preview();
    assert_eq!(
        preview[0].sql,
        "update s.t set label = $1 where ctid = $2 and label is not distinct from $3"
    );
    let param = |value: &str| Some(Param::Text(value.into()));
    assert_eq!(preview[0].params[1..], [param("(0,2)"), param("dup")]);

    let session = Scripted {
        details: TableDetails {
            row_locator: None,
            ..details
        },
        rows: rows(&["label"], &[&["dup"]]),
        rows_affected: 1,
        xact_state: "1",
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), Engine::Postgres, "s", "t", 10)
        .await
        .unwrap();
    let refused = grid.edit_cell(0, "label", None).unwrap_err();
    assert!(matches!(refused, CoreError::NotEditable(_)));
}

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

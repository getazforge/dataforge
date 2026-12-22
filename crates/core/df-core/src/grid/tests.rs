//! Editing against a scripted session: what is sent, and what stays pending.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, Column, ColumnInfo, DriverError, ErrorKind, ExecOutcome, KeyInfo, RowSet,
    RowStream, SchemaObjects, ServerInfo, Session, TableDetails,
};

use super::{Change, TableGrid};
use crate::{CoreError, TxMode, TxState};

/// Answers every SELECT with `rows` and every write with `rows_affected`.
#[derive(Debug)]
struct Scripted {
    details: TableDetails,
    rows: RowSet,
    rows_affected: u64,
    sent: Vec<String>,
}

#[async_trait]
impl Session for Scripted {
    async fn execute_with_params(
        &mut self,
        sql: &str,
        _params: &[Option<String>],
        _max_rows: usize,
    ) -> Result<ExecOutcome, DriverError> {
        self.sent.push(sql.to_owned());
        let first = sql.split_whitespace().next().unwrap_or_default();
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

    fn closer(&self) -> Arc<dyn Closer> {
        unimplemented!("grid editing never closes its session")
    }

    async fn server_info(&mut self) -> Result<ServerInfo, DriverError> {
        Err(DriverError::new(ErrorKind::Unsupported, "not scripted"))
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
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), "s", "t", 10)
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
        [Some("y".into()), None, Some("1".into())]
    );

    assert!(matches!(grid.revert(1), Some(Change::Delete { .. })));
    assert_eq!(grid.pending().len(), 1);
    assert_eq!(grid.revert(5), None);
    assert!(grid.take_sent().is_empty());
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
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), "s", "t", 10)
        .await
        .unwrap();
    assert_eq!(
        grid.take_sent().last().unwrap(),
        "select ctid, * from s.t limit 11"
    );
    assert_eq!(grid.window().columns.len(), 1);
    grid.edit_cell(1, "label", Some("one".into())).unwrap();
    let preview = grid.preview();
    assert_eq!(preview[0].sql, "update s.t set label = $1 where ctid = $2");
    assert_eq!(preview[0].params[1].as_deref(), Some("(0,2)"));

    let session = Scripted {
        details: TableDetails {
            row_locator: None,
            ..details
        },
        rows: rows(&["label"], &[&["dup"]]),
        rows_affected: 1,
        sent: Vec::new(),
    };
    let mut grid = TableGrid::open(Box::new(session), "s", "t", 10)
        .await
        .unwrap();
    let refused = grid.edit_cell(0, "label", None).unwrap_err();
    assert!(matches!(refused, CoreError::NotEditable(_)));
}

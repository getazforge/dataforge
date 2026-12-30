//! Editing against a scripted session: what is sent, and what stays pending.

use std::sync::Arc;

use async_trait::async_trait;
use df_driver_api::{
    Canceller, Closer, Column, ColumnInfo, DriverError, Engine, ErrorKind, ExecOutcome, KeyInfo,
    RowSet, RowStream, SchemaObjects, ServerInfo, Session, TableDetails,
};

use super::TableGrid;

mod editing;
mod reading;
mod submit;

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

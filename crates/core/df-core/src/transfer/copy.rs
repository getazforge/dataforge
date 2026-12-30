//! Copies a table to another data source. Rows are read and inserted in batches, so memory
//! holds one batch whatever the size of the table. The rows are written in one
//! transaction: all of them are stored, or none, and a replaced table keeps what it had.

use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{ColumnInfo, Engine, ExecOutcome, Row, Session, TableDetails};
use df_sql::ddl::{Column, TableDesign};

use super::{Class, read_columns, select, types, use_utc};
use crate::grid::quoting::qualified;
use crate::import::{Insert, Record, Written};
use crate::query::{begin_statement, rollback_statement};
use crate::schema::dialect;
use crate::{CoreError, ScriptConfirmation};

/// Rows per read and per INSERT, at most.
const BATCH_ROWS: usize = 500;
/// Bytes of values that close an INSERT early, well under what a server takes at once.
const STATEMENT_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableId {
    pub schema: String,
    pub table: String,
}

impl TableId {
    fn name(&self) -> String {
        format!("{}.{}", self.schema, self.table)
    }
}

/// A column of the source and the column of the target that takes its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnMap {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyMode {
    /// Make the table. One that is already there stops the copy.
    Create,
    /// Add to the rows of an existing table.
    Append,
    /// Delete the rows of an existing table and put the source's in their place.
    /// `confirmed` is the `schema.table` the user named to allow it.
    Replace { confirmed: String },
}

#[derive(Clone, Debug)]
pub struct CopyPlan {
    pub source: TableId,
    pub target: TableId,
    /// Both sessions are on the same data source.
    pub same_database: bool,
    pub columns: Vec<ColumnMap>,
    pub mode: CopyMode,
}

impl CopyPlan {
    /// Refused before anything is read or sent.
    fn check(&self) -> Result<(), CoreError> {
        let target = self.target.name();
        // A table read while it is written to would never end, or lose its rows.
        if self.same_database && target.eq_ignore_ascii_case(&self.source.name()) {
            return Err(CoreError::CopyOntoItself(target));
        }
        if let CopyMode::Replace { confirmed } = &self.mode
            && *confirmed != target
        {
            return Err(CoreError::ReplaceNotConfirmed(target));
        }
        if self.columns.is_empty() {
            return Err(CoreError::NothingToCopy);
        }
        Ok(())
    }
}

/// Copies the mapped columns of every row and returns how many the target stored.
/// `progress` hears the running total, which is not stored until the copy ends. Setting
/// `cancel` stops it and leaves the target's rows as they were.
///
/// MySQL and MariaDB commit `create table` by itself: there a copy that does not end
/// leaves the new table, empty.
pub async fn copy_table(
    (source, from): (&mut dyn Session, Engine),
    (target, to): (&mut dyn Session, Engine),
    plan: &CopyPlan,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CoreError> {
    dialect::of(from)?;
    dialect::of(to)?;
    plan.check()?;
    let details = read_columns(source, &plan.source.schema, &plan.source.table).await?;
    let columns = mapped(&details, &plan.columns)?;
    use_utc(source, from).await?;
    use_utc(target, to).await?;
    if to.speaks_mysql() {
        // Otherwise a value too long for its column is cut, and only warned about.
        let strict = "set session sql_mode = concat(@@sql_mode, ',STRICT_ALL_TABLES')";
        target.execute(strict, 0).await?;
    }
    let create = match plan.mode {
        CopyMode::Create => Some(create_statement((from, to), &details, &columns, plan)?),
        CopyMode::Append | CopyMode::Replace { .. } => None,
    };
    if let Some(create) = create.as_deref().filter(|_| to.speaks_mysql()) {
        target.execute(create, 0).await?;
    }
    target.execute(begin_statement(to), 0).await?;
    let read = select(
        from,
        (&plan.source.schema, &plan.source.table),
        &columns,
        &[],
        from == to,
    );
    let write = Write {
        engine: to,
        table: qualified(to, &plan.target.schema, &plan.target.table),
        names: plan.columns.iter().map(|c| c.to.clone()).collect(),
        written: columns
            .iter()
            .map(|c| Written::of(from, &c.type_name))
            .collect(),
        classes: columns
            .iter()
            .map(|c| Class::of(from, &c.type_name))
            .collect(),
        keep_offset: from == to,
    };
    let copied = async {
        if let Some(create) = create.as_deref().filter(|_| !to.speaks_mysql()) {
            target.execute(create, 0).await?;
        }
        if matches!(plan.mode, CopyMode::Replace { .. }) {
            let delete = format!("delete from {}", write.table);
            target.execute(&delete, 0).await?;
        }
        write.rows(source, &read, target, cancel, progress).await
    }
    .await;
    match copied {
        Ok(rows) if !cancel.load(Ordering::Relaxed) => {
            target.execute("commit", 0).await?;
            Ok(rows)
        }
        ended => {
            // Best effort: the copy's error matters more than a failed rollback.
            let _ = target.execute(rollback_statement(to), 0).await;
            // A cancelled statement fails in whatever words the server has for it.
            if cancel.load(Ordering::Relaxed) {
                Err(CoreError::CopyCancelled)
            } else {
                ended
            }
        }
    }
}

/// The source's columns that are copied, in the order of the mapping.
fn mapped<'a>(
    details: &'a TableDetails,
    map: &[ColumnMap],
) -> Result<Vec<&'a ColumnInfo>, CoreError> {
    map.iter()
        .map(|column| {
            let found = details.columns.iter().find(|c| c.name == column.from);
            found.ok_or_else(|| CoreError::UnknownColumn(column.from.clone()))
        })
        .collect()
}

/// The new table: the mapped columns, `not null` where the source's are, and its primary
/// key when every column of it is copied.
fn create_statement(
    (from, to): (Engine, Engine),
    details: &TableDetails,
    columns: &[&ColumnInfo],
    plan: &CopyPlan,
) -> Result<String, CoreError> {
    let target_name = |source: &String| {
        let found = plan.columns.iter().find(|c| &c.from == source);
        found.map(|c| c.to.clone())
    };
    let key = details.primary_key().map(|key| &key.columns);
    let primary_key: Option<Vec<String>> =
        key.and_then(|key| key.iter().map(target_name).collect());
    let design = TableDesign {
        schema: plan.target.schema.clone(),
        table: plan.target.table.clone(),
        columns: columns
            .iter()
            .zip(&plan.columns)
            .map(|(column, map)| {
                let is_key = key.is_some_and(|key| key.contains(&column.name));
                Column {
                    name: map.to.clone(),
                    data_type: types::column_type(from, &column.type_name, to, is_key),
                    not_null: !column.nullable,
                }
            })
            .collect(),
        primary_key: primary_key.unwrap_or_default(),
        ..TableDesign::default()
    };
    let confirmation = ScriptConfirmation::create_table(to, &design)?;
    Ok(confirmation.script().trim_end_matches(';').to_owned())
}

/// What the rows are inserted into.
struct Write {
    engine: Engine,
    table: String,
    names: Vec<String>,
    written: Vec<Written>,
    classes: Vec<Class>,
    keep_offset: bool,
}

impl Write {
    async fn rows(
        &self,
        source: &mut dyn Session,
        read: &str,
        target: &mut dyn Session,
        cancel: &AtomicBool,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, CoreError> {
        let mut stream = source.scan(read).await?;
        let mut copied = 0;
        let mut records = Vec::new();
        let mut bytes = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CoreError::CopyCancelled);
            }
            let batch = stream.next_batch(BATCH_ROWS).await?;
            let last = batch.is_empty();
            for row in batch {
                let fields = self.values(row);
                bytes += fields.iter().flatten().map(String::len).sum::<usize>();
                records.push(Record { line: 0, fields });
                if records.len() == BATCH_ROWS || bytes >= STATEMENT_BYTES {
                    copied += self.insert(target, &records).await?;
                    progress(copied);
                    records.clear();
                    bytes = 0;
                }
            }
            if last {
                break;
            }
        }
        if !records.is_empty() {
            copied += self.insert(target, &records).await?;
            progress(copied);
        }
        Ok(copied)
    }

    /// The source's text as the target reads it.
    fn values(&self, row: Row) -> Vec<Option<String>> {
        row.into_iter()
            .zip(&self.classes)
            .map(|(value, class)| {
                let value = value?;
                Some(match class {
                    // A `bit` column takes `1` and `0`, not `true` and `t`.
                    Class::Bool => match value.as_str() {
                        "true" | "t" => "1".to_owned(),
                        "false" | "f" => "0".to_owned(),
                        _ => value,
                    },
                    Class::Instant if !self.keep_offset => without_utc(&value).to_owned(),
                    _ => value,
                })
            })
            .collect()
    }

    async fn insert(&self, target: &mut dyn Session, records: &[Record]) -> Result<u64, CoreError> {
        let insert = Insert::new(
            self.engine,
            &self.table,
            Some(&self.names),
            records,
            &self.written,
        );
        let inserted = target.execute(&insert.sql, 0).await;
        // A session keeps what it sends until asked: here, every row of the table.
        target.take_sent();
        match inserted? {
            ExecOutcome::Command { rows_affected } => Ok(rows_affected),
            ExecOutcome::Rows(_) => Err(CoreError::UnexpectedResult("an insert".to_owned())),
        }
    }
}

/// A point in time printed in UTC, without saying so: not every engine reads the offset.
pub(crate) fn without_utc(value: &str) -> &str {
    let value = value.strip_suffix(" +00:00").unwrap_or(value);
    value.strip_suffix("+00").unwrap_or(value)
}

#[cfg(test)]
mod tests;

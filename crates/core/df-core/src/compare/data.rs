//! Data compare of two tables or two results (GRD-019): rows are matched by the values of
//! the key, and reported as added, removed or changed. A row is held only until its pair
//! arrives, so two tables that mostly agree are compared in little memory.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

use df_driver_api::{ColumnInfo, Engine, Row, RowSet, Session};

use crate::transfer::{Class, TableId, read_columns, select, use_utc, without_utc};
use crate::{CoreError, schema::dialect};

/// Rows per read.
const BATCH_ROWS: usize = 1_000;
/// Differing rows kept to be shown; all of them are counted.
const KEPT: usize = 10_000;
/// Rows waiting for their pair at once, past which the compare gives up.
const WAITING: usize = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Only the right side has the row.
    Added,
    /// Only the left side has it.
    Removed,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub change: Change,
    /// The right side's values; the left's for a removed row.
    pub values: Row,
    /// The left side's values of a changed row.
    pub before: Row,
    /// Which columns of a changed row differ.
    pub differing: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataDiff {
    /// The columns both sides have, the ones compared.
    pub columns: Vec<String>,
    pub only_left: Vec<String>,
    pub only_right: Vec<String>,
    /// The first differing rows, in the order they were found.
    pub rows: Vec<DiffRow>,
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    pub unchanged: u64,
    /// A result held only its first rows, so only those were compared.
    pub partial: bool,
}

/// A column of one side.
struct Named<'a> {
    name: &'a str,
    class: Class,
}

impl<'a> Named<'a> {
    fn new(engine: Engine, name: &'a str, type_name: &str) -> Self {
        Self {
            name,
            class: Class::of(engine, type_name),
        }
    }
}

fn of_result(engine: Engine, set: &RowSet) -> Vec<Named<'_>> {
    let columns = set.columns.iter();
    columns
        .map(|c| Named::new(engine, &c.name, &c.type_name))
        .collect()
}

fn of_table(engine: Engine, columns: &[ColumnInfo]) -> Vec<Named<'_>> {
    let columns = columns.iter();
    columns
        .map(|c| Named::new(engine, &c.name, &c.type_name))
        .collect()
}

/// Which columns are compared and how.
struct Shape {
    /// The position on each side of every compared column.
    positions: Vec<(usize, usize)>,
    classes: Vec<Class>,
    /// Which compared columns make the key.
    key: Vec<usize>,
}

impl Shape {
    fn new(left: &[Named], right: &[Named], key: &[String]) -> Result<(Self, DataDiff), CoreError> {
        let find = |columns: &[Named], name: &str| {
            let exact = columns.iter().position(|c| c.name == name);
            exact.or_else(|| {
                columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(name))
            })
        };
        let mut diff = DataDiff::default();
        let mut positions = Vec::new();
        let mut classes = Vec::new();
        for (ix, column) in left.iter().enumerate() {
            match find(right, column.name) {
                Some(other) => {
                    diff.columns.push(column.name.to_owned());
                    positions.push((ix, other));
                    classes.push(shared(column.class, right[other].class));
                }
                None => diff.only_left.push(column.name.to_owned()),
            }
        }
        let paired = |ix| positions.iter().any(|&(_, other)| other == ix);
        diff.only_right = right
            .iter()
            .enumerate()
            .filter(|(ix, _)| !paired(*ix))
            .map(|(_, c)| c.name.to_owned())
            .collect();
        let key = key
            .iter()
            .map(|name| {
                let found = diff.columns.iter().position(|c| c == name);
                found.ok_or_else(|| CoreError::UnknownColumn(name.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if key.is_empty() {
            return Err(CoreError::NoCompareKey);
        }
        let shape = Self {
            positions,
            classes,
            key,
        };
        Ok((shape, diff))
    }
}

/// How the values of two columns are read to be the same: a boolean on one side is one on
/// the other, even where that side stores a number.
fn shared(left: Class, right: Class) -> Class {
    let weight = |class| match class {
        Class::Bool => 6,
        Class::Binary => 5,
        Class::Instant => 4,
        Class::Uuid => 3,
        Class::Real => 2,
        Class::Double | Class::Decimal(_) | Class::DateTime | Class::Time => 1,
        _ => 0,
    };
    if weight(right) > weight(left) {
        right
    } else {
        left
    }
}

/// The text a value is compared by, the same for every way the engines print it.
fn canonical(class: Class, value: &str) -> String {
    match class {
        Class::Bool => match value {
            "true" | "t" => "1".to_owned(),
            "false" | "f" => "0".to_owned(),
            _ => value.to_owned(),
        },
        Class::Binary => {
            let hex = ["\\x", "0x", "X'"]
                .iter()
                .find_map(|prefix| value.strip_prefix(prefix))
                .unwrap_or(value);
            hex.trim_end_matches('\'').to_ascii_lowercase()
        }
        Class::Uuid => value.to_ascii_lowercase(),
        Class::Real => value
            .parse::<f32>()
            .map_or_else(|_| value.to_owned(), |n| n.to_string()),
        Class::Double => value
            .parse::<f64>()
            .map_or_else(|_| value.to_owned(), |n| n.to_string()),
        Class::Decimal(_) => trim_fraction(value),
        Class::Instant => trim_fraction(without_utc(value)),
        Class::DateTime | Class::Time => trim_fraction(value),
        _ => value.to_owned(),
    }
}

/// `1.50` as `1.5` and `10:00:00.000` as `10:00:00`.
fn trim_fraction(value: &str) -> String {
    match value.rsplit_once('.') {
        Some((whole, fraction)) if fraction.bytes().all(|b| b.is_ascii_digit()) => {
            match fraction.trim_end_matches('0') {
                "" => whole.to_owned(),
                fraction => format!("{whole}.{fraction}"),
            }
        }
        _ => value.to_owned(),
    }
}

type Key = Vec<Option<String>>;

/// Pairs the rows of both sides as they arrive.
struct Matcher {
    shape: Shape,
    diff: DataDiff,
    left: HashMap<Key, VecDeque<Row>>,
    right: HashMap<Key, VecDeque<Row>>,
    waiting: usize,
}

impl Matcher {
    fn new(shape: Shape, diff: DataDiff) -> Self {
        Self {
            shape,
            diff,
            left: HashMap::new(),
            right: HashMap::new(),
            waiting: 0,
        }
    }

    fn key(&self, row: &Row) -> Key {
        let value = |&ix: &usize| {
            let value = row[ix].as_deref();
            value.map(|value| canonical(self.shape.classes[ix], value))
        };
        self.shape.key.iter().map(value).collect()
    }

    /// Takes a row of the left side, or of the right one.
    fn take(&mut self, mut row: Row, left: bool) -> Result<(), CoreError> {
        let row: Row = self
            .shape
            .positions
            .iter()
            .map(|&(l, r)| row.get_mut(if left { l } else { r }).and_then(Option::take))
            .collect();
        let key = self.key(&row);
        let others = if left {
            &mut self.right
        } else {
            &mut self.left
        };
        if let Some(waiting) = others.get_mut(&key)
            && let Some(other) = waiting.pop_front()
        {
            if waiting.is_empty() {
                others.remove(&key);
            }
            self.waiting -= 1;
            let (before, after) = if left { (row, other) } else { (other, row) };
            self.pair(before, after);
            return Ok(());
        }
        if self.waiting == WAITING {
            return Err(CoreError::TooManyUnmatched(WAITING));
        }
        self.waiting += 1;
        let own = if left {
            &mut self.left
        } else {
            &mut self.right
        };
        own.entry(key).or_default().push_back(row);
        Ok(())
    }

    fn pair(&mut self, before: Row, after: Row) {
        let differing: Vec<usize> = (0..before.len())
            .filter(|&ix| {
                let class = self.shape.classes[ix];
                let read = |row: &Row| row[ix].as_deref().map(|v| canonical(class, v));
                read(&before) != read(&after)
            })
            .collect();
        if differing.is_empty() {
            self.diff.unchanged += 1;
            return;
        }
        self.diff.changed += 1;
        self.keep(DiffRow {
            change: Change::Changed,
            values: after,
            before,
            differing,
        });
    }

    fn keep(&mut self, row: DiffRow) {
        if self.diff.rows.len() < KEPT {
            self.diff.rows.push(row);
        }
    }

    /// What never got a pair was added or removed.
    fn finish(mut self) -> DataDiff {
        let left = std::mem::take(&mut self.left);
        let right = std::mem::take(&mut self.right);
        for (waiting, change) in [(left, Change::Removed), (right, Change::Added)] {
            let mut rows: Vec<(Key, VecDeque<Row>)> = waiting.into_iter().collect();
            rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            for values in rows.into_iter().flat_map(|(_, rows)| rows) {
                match change {
                    Change::Removed => self.diff.removed += 1,
                    _ => self.diff.added += 1,
                }
                self.keep(DiffRow {
                    change,
                    values,
                    before: Vec::new(),
                    differing: Vec::new(),
                });
            }
        }
        self.diff
    }
}

/// Compares two results already read, by the columns `key` of both.
pub fn compare_results(
    (left_engine, left): (Engine, &RowSet),
    (right_engine, right): (Engine, &RowSet),
    key: &[String],
) -> Result<DataDiff, CoreError> {
    let (shape, diff) = Shape::new(
        &of_result(left_engine, left),
        &of_result(right_engine, right),
        key,
    )?;
    let mut matcher = Matcher::new(shape, diff);
    for (set, is_left) in [(left, true), (right, false)] {
        for row in &set.rows {
            matcher.take(row.clone(), is_left)?;
        }
    }
    let mut diff = matcher.finish();
    diff.partial = left.has_more || right.has_more;
    Ok(diff)
}

/// Compares every row of two tables by the columns `key`, reading both as they stream.
pub async fn compare_tables(
    (left, left_engine, left_table): (&mut dyn Session, Engine, &TableId),
    (right, right_engine, right_table): (&mut dyn Session, Engine, &TableId),
    key: &[String],
    cancel: &AtomicBool,
) -> Result<DataDiff, CoreError> {
    dialect::of(left_engine)?;
    dialect::of(right_engine)?;
    let left_columns = read_columns(left, &left_table.schema, &left_table.table).await?;
    let right_columns = read_columns(right, &right_table.schema, &right_table.table).await?;
    let (mut shape, diff) = Shape::new(
        &of_table(left_engine, &left_columns.columns),
        &of_table(right_engine, &right_columns.columns),
        key,
    )?;
    // Only the shared columns are read, so a row then has them in the order compared.
    let (left_read, right_read): (Vec<_>, Vec<_>) = shape
        .positions
        .iter()
        .map(|&(l, r)| (&left_columns.columns[l], &right_columns.columns[r]))
        .unzip();
    shape.positions = (0..left_read.len()).map(|ix| (ix, ix)).collect();
    let order = |columns: &[&ColumnInfo]| {
        let names = shape.key.iter().map(|&ix| columns[ix].name.clone());
        names.collect::<Vec<_>>()
    };
    let read = |engine, table: &TableId, columns: &[&ColumnInfo]| {
        let name = (table.schema.as_str(), table.table.as_str());
        select(engine, name, columns, &order(columns), false)
    };
    let left_sql = read(left_engine, left_table, &left_read);
    let right_sql = read(right_engine, right_table, &right_read);
    use_utc(left, left_engine).await?;
    use_utc(right, right_engine).await?;

    let mut matcher = Matcher::new(shape, diff);
    let mut left = left.scan(&left_sql).await?;
    let mut right = right.scan(&right_sql).await?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::CompareCancelled);
        }
        let left_batch = left.next_batch(BATCH_ROWS).await?;
        let right_batch = right.next_batch(BATCH_ROWS).await?;
        if left_batch.is_empty() && right_batch.is_empty() {
            return Ok(matcher.finish());
        }
        // In turns, so that equal tables never have more than one batch waiting.
        let mut right_batch = right_batch.into_iter();
        for row in left_batch {
            matcher.take(row, true)?;
            if let Some(row) = right_batch.next() {
                matcher.take(row, false)?;
            }
        }
        for row in right_batch {
            matcher.take(row, false)?;
        }
    }
}

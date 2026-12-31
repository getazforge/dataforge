//! What the two trees show, row by row: each table and, when it is open, its columns and
//! indexes, with what is known of them on either side.

use std::collections::{HashMap, HashSet};

use df_core::compare::column_clause;
use df_core::{ComparedTable, Comparison, Difference};
use df_driver_api::{IndexDefinition, TableDefinition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Table,
    Column,
    Index,
    /// The keys and checks of a table both sides have.
    Constraints,
    /// Of any kind, left out by the core.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Identical,
    /// Only the origin has it.
    Missing,
    /// Only the target has it.
    Extra,
    Changed,
    NotCompared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// The position of its table among the compared ones.
    pub table: Option<usize>,
    pub name: String,
    /// What is said of it beside its name.
    pub details: [String; 2],
    pub state: State,
    /// The positions of its differences; a table has those of its columns and indexes too.
    pub differences: Vec<usize>,
}

impl Row {
    /// Whether both stand for the same object.
    pub fn is(&self, other: &Self) -> bool {
        (self.kind, self.table, &self.name) == (other.kind, other.table, &other.name)
    }
}

/// The tables that both sides have and that differ.
pub fn changed(comparison: &Comparison) -> HashSet<String> {
    let differing: HashSet<_> = comparison
        .differences
        .iter()
        .map(Difference::table)
        .collect();
    let both = |table: &&ComparedTable| table.origin.is_some() && table.target.is_some();
    let tables = comparison.tables.iter().filter(both);
    tables
        .map(|table| table.name.clone())
        .filter(|name| differing.contains(name.as_str()))
        .collect()
}

/// The rows from top to bottom, with what was not compared last.
pub fn rows(comparison: &Comparison, expanded: &HashSet<String>, show_identical: bool) -> Vec<Row> {
    let mut differences: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, difference) in comparison.differences.iter().enumerate() {
        differences.entry(difference.table()).or_default().push(at);
    }
    let mut rows = Vec::new();
    for (at, table) in comparison.tables.iter().enumerate() {
        let differences = differences.remove(table.name.as_str()).unwrap_or_default();
        let state = state_of(table.origin.is_some(), table.target.is_some(), &differences);
        if state == State::Identical && !show_identical {
            continue;
        }
        let parts = expanded.contains(&table.name).then(|| {
            let of_table = differences.iter();
            let of_table = of_table.map(|&at| (at, &comparison.differences[at]));
            parts(at, table, &of_table.collect::<Vec<_>>())
        });
        rows.push(Row {
            kind: Kind::Table,
            table: Some(at),
            name: table.name.clone(),
            details: Default::default(),
            state,
            differences,
        });
        let shown = |row: &Row| show_identical || row.state != State::Identical;
        rows.extend(parts.into_iter().flatten().filter(shown));
    }
    let skipped = comparison.skipped.iter().map(|name| (name, ""));
    let not_compared = comparison.not_compared.iter();
    let not_compared = not_compared.map(|left| (&left.object, left.reason.as_str()));
    rows.extend(skipped.chain(not_compared).map(|(name, reason)| Row {
        kind: Kind::Other,
        table: None,
        name: name.clone(),
        details: [reason.to_owned(), String::new()],
        state: State::NotCompared,
        differences: Vec::new(),
    }));
    rows
}

fn state_of(in_origin: bool, in_target: bool, differences: &[usize]) -> State {
    match (in_origin, in_target) {
        (true, false) => State::Missing,
        (false, true) => State::Extra,
        _ if differences.is_empty() => State::Identical,
        _ => State::Changed,
    }
}

fn parts(at: usize, table: &ComparedTable, differences: &[(usize, &Difference)]) -> Vec<Row> {
    let sides = [&table.origin, &table.target].map(Option::as_ref);
    let columns = sides.map(|side| named(side, |table| &table.columns, |c| &c.name, column_clause));
    let indexes = sides.map(|side| named(side, |table| &table.indexes, |i| &i.name, index_text));
    let mut rows = Vec::new();
    for (kind, [origin, target]) in [(Kind::Column, columns), (Kind::Index, indexes)] {
        let only_target = target.iter().filter(|(name, _)| !has(&origin, name));
        for (name, _) in origin.iter().chain(only_target) {
            let own = differences.iter().filter(|(_, difference)| {
                part(difference).is_some_and(|(of, part)| (of, part) == (kind, name.as_str()))
            });
            let own: Vec<usize> = own.map(|(at, _)| *at).collect();
            rows.push(Row {
                kind,
                table: Some(at),
                name: name.clone(),
                state: state_of(has(&origin, name), has(&target, name), &own),
                details: [&origin, &target].map(|side| {
                    let found = side.iter().find(|(other, _)| other == name);
                    found.map(|(_, detail)| detail.clone()).unwrap_or_default()
                }),
                differences: own,
            });
        }
    }
    // One that a single side has is created or dropped with them.
    if let [Some(origin), Some(target)] = sides
        && !(origin.constraints.is_empty() && target.constraints.is_empty())
    {
        rows.push(Row {
            kind: Kind::Constraints,
            table: Some(at),
            name: "keys and checks".to_owned(),
            details: Default::default(),
            state: State::NotCompared,
            differences: Vec::new(),
        });
    }
    rows
}

/// The parts of one kind that a side of a table has: the name and the detail of each.
fn named<T>(
    side: Option<&TableDefinition>,
    parts: impl Fn(&TableDefinition) -> &Vec<T>,
    name: impl Fn(&T) -> &String,
    detail: impl Fn(&T) -> String,
) -> Vec<(String, String)> {
    let parts = side.map(parts).into_iter().flatten();
    parts
        .map(|part| (name(part).clone(), detail(part)))
        .collect()
}

fn has(parts: &[(String, String)], name: &str) -> bool {
    parts.iter().any(|(other, _)| other == name)
}

fn index_text(index: &IndexDefinition) -> String {
    let unique = if index.unique { "unique " } else { "" };
    format!("{unique}{} {}", index.method, index.elements)
}

/// The column or index a difference is about; `None` for a whole table.
fn part(difference: &Difference) -> Option<(Kind, &str)> {
    Some(match difference {
        Difference::MissingTable { .. } | Difference::ExtraTable { .. } => return None,
        Difference::MissingColumn { column, .. } | Difference::ColumnType { column, .. } => {
            (Kind::Column, &column.name)
        }
        Difference::ExtraColumn { name, .. }
        | Difference::Nullability { name, .. }
        | Difference::Default { name, .. } => (Kind::Column, name),
        Difference::MissingIndex { index, .. } | Difference::ChangedIndex { index, .. } => {
            (Kind::Index, &index.name)
        }
        Difference::ExtraIndex { name, .. } => (Kind::Index, name),
    })
}

//! A MongoDB collection in a table tab. Its statements are shell expressions, which the
//! driver runs, and hold their values as literals: BSON has no placeholders. The filter
//! and the sort are the documents `find` and `sort` take.

use df_driver_api::{Column, ColumnInfo};
use df_sql::mongo::{CellError, MIXED, UNKNOWN, Value};

use super::Window;
use super::edit::{Change, RowId, Staged};
use super::sql::TableQuery;
use crate::CoreError;

/// The field that identifies a document.
const ID: &str = "_id";

pub(super) fn page(query: &TableQuery<'_>, offset: u64, limit: usize) -> String {
    let skip = match offset {
        0 => String::new(),
        offset => format!(".skip({offset})"),
    };
    format!("{}{skip}.limit({limit})", all(query))
}

/// The last `limit` documents, by `_id` backwards.
pub(super) fn last(query: &TableQuery<'_>, limit: usize) -> String {
    format!("{}.sort({{{ID}: -1}}).limit({limit})", find(query))
}

pub(super) fn all(query: &TableQuery<'_>) -> String {
    let order = match query.order.trim() {
        "" => format!("{{{ID}: 1}}"),
        order => order.to_owned(),
    };
    format!("{}.sort({order})", find(query))
}

pub(super) fn count(query: &TableQuery<'_>) -> String {
    format!("{}.countDocuments({})", query.table, filter(query))
}

fn find(query: &TableQuery<'_>) -> String {
    format!("{}.find({})", query.table, filter(query))
}

fn filter<'q>(query: &TableQuery<'q>) -> &'q str {
    match query.filter.trim() {
        "" => "{}",
        filter => filter,
    }
}

/// The statement for `change` on `collection`, whose `columns` say the type of each value.
pub(super) fn statement(collection: &str, columns: &[ColumnInfo], change: &Change) -> String {
    match change {
        Change::Update { row, set, .. } => {
            let set = set.iter().map(|(name, value)| match value.value() {
                Some(text) => (name.clone(), checked(columns, name, text)),
                None => (name.clone(), Value::Null),
            });
            let update = Value::Object(vec![("$set".to_owned(), Value::Object(set.collect()))]);
            format!("{collection}.updateOne({}, {})", by_id(row), update.shell())
        }
        // An empty cell of a new document is a field it does not have.
        Change::Insert { values } => {
            let fields = values.iter().filter_map(|(name, value)| {
                let text = value.value().as_deref()?;
                Some((name.clone(), checked(columns, name, text)))
            });
            let document = Value::Object(fields.collect());
            format!("{collection}.insertOne({})", document.shell())
        }
        Change::Delete { row, .. } => format!("{collection}.deleteOne({})", by_id(row)),
    }
}

/// The filter that finds the document `row` names.
fn by_id(row: &RowId) -> String {
    let fields: Vec<_> = row
        .0
        .iter()
        .map(|(name, literal)| format!("{name}: {literal}"))
        .collect();
    format!("{{{}}}", fields.join(", "))
}

// `check` accepted the text for the column's type before the change was made pending, and
// `lay_out` rewrites the text whenever it changes the type.
#[allow(clippy::expect_used)]
fn checked(columns: &[ColumnInfo], name: &str, text: &str) -> Value {
    literal(columns, name, text).expect("a checked value")
}

/// The value the cell `text` of the column `name` stands for.
pub(super) fn literal(columns: &[ColumnInfo], name: &str, text: &str) -> Result<Value, CellError> {
    let column = columns.iter().find(|c| c.name == name);
    Value::from_cell(text, column.map_or(UNKNOWN, |c| c.type_name.as_str()))
}

/// Refuses a value the column cannot take, and a field `$set` cannot name.
pub(super) fn check(
    columns: &[ColumnInfo],
    name: &str,
    value: Option<&str>,
) -> Result<(), CoreError> {
    if name.contains('.') || name.starts_with('$') || name.is_empty() {
        return Err(CoreError::FieldIsPath(name.to_owned()));
    }
    if let Some(text) = value {
        literal(columns, name, text)?;
    }
    Ok(())
}

/// Lays a new page out over the `columns` known so far, adding those it brings: documents
/// have the fields they want, and the tab shows all its pages under one header. A column
/// that turns out to hold several types shows literals from then on, which say the type of
/// each value, and its pending values are rewritten so that they keep theirs.
pub(super) fn lay_out(columns: &mut Vec<ColumnInfo>, window: &mut Window, pending: &mut [Change]) {
    for (index, shown) in window.columns.iter().enumerate() {
        let Some(known) = columns.iter_mut().find(|c| c.name == shown.name) else {
            columns.push(ColumnInfo {
                name: shown.name.clone(),
                type_name: shown.type_name.clone(),
                nullable: true,
                enum_labels: Vec::new(),
            });
            continue;
        };
        if shown.type_name == UNKNOWN || shown.type_name == known.type_name {
            continue;
        }
        let mut edits = pending_values(pending, &shown.name).peekable();
        if known.type_name == UNKNOWN && edits.peek().is_none() {
            known.type_name.clone_from(&shown.type_name);
            continue;
        }
        edits.for_each(|text| to_literal(text, &known.type_name));
        let cells = window.rows.iter_mut().filter_map(|row| row.get_mut(index));
        cells
            .flatten()
            .for_each(|text| to_literal(text, &shown.type_name));
        known.type_name = MIXED.to_owned();
    }
    let places: Vec<_> = columns
        .iter()
        .map(|known| window.columns.iter().position(|c| c.name == known.name))
        .collect();
    for row in &mut window.rows {
        let cell = |place: &Option<usize>| row.get_mut((*place)?)?.take();
        *row = places.iter().map(cell).collect();
    }
    let header = columns.iter().map(|known| Column {
        name: known.name.clone(),
        type_name: known.type_name.clone(),
    });
    window.columns = header.collect();
}

/// The indented JSON of a cell that holds an array or an object, to edit it on several
/// lines; `None` for any other cell.
pub fn nested_json(text: &str, type_name: &str) -> Option<String> {
    if !matches!(type_name, "array" | "object" | MIXED) {
        return None;
    }
    match Value::from_cell(text, type_name).ok()? {
        value @ (Value::Array(_) | Value::Object(_)) => Some(value.pretty_json()),
        _ => None,
    }
}

/// What was typed for a cell of `type_name`, as the cell will show it.
pub fn cell_text(text: &str, type_name: &str) -> Result<String, CellError> {
    let value = Value::from_cell(text, type_name)?;
    Ok(value.cell(type_name).unwrap_or_default())
}

/// The values waiting to be written to the column `name`.
fn pending_values<'p>(
    pending: &'p mut [Change],
    name: &'p str,
) -> impl Iterator<Item = &'p mut String> {
    pending
        .iter_mut()
        .flat_map(|change| match change {
            Change::Update { set: values, .. } | Change::Insert { values } => values.as_mut_slice(),
            Change::Delete { .. } => &mut [],
        })
        .filter(move |(column, _)| column == name)
        .filter_map(|(_, value)| match value {
            Staged::Value(value) => value.as_mut(),
            Staged::Default | Staged::Expression(_) => None,
        })
}

/// Rewrites a cell of a column of `type_name` as one of a mixed column.
fn to_literal(text: &mut String, type_name: &str) {
    let value = Value::from_cell(text, type_name).ok();
    if let Some(literal) = value.and_then(|value| value.cell(MIXED)) {
        *text = literal;
    }
}

#[cfg(test)]
mod tests;

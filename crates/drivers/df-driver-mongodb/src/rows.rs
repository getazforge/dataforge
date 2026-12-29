//! Documents as rows: a collection has no columns of its own, so a result has those of the
//! documents in it.

use std::collections::HashMap;

use df_driver_api::{Column, RowSet};
use df_sql::mongo::{Value, common_type};

use crate::value::Fields;

/// A row per document and a column per top-level field; a field a document lacks is null.
pub(crate) fn from_documents(mut documents: Vec<Fields>, max_rows: usize) -> RowSet {
    let has_more = documents.len() > max_rows;
    documents.truncate(max_rows);
    let columns = columns(&documents);
    let at: HashMap<&str, usize> = columns
        .iter()
        .enumerate()
        .map(|(at, column)| (column.name.as_str(), at))
        .collect();
    let rows = documents
        .iter()
        .map(|fields| {
            let mut row = vec![None; columns.len()];
            // Backwards, so that of a field stored twice the first stands: it is the one
            // the server finds and updates.
            for (name, value) in fields.iter().rev() {
                if let Some(&at) = at.get(name.as_str()) {
                    row[at] = value.cell(&columns[at].type_name);
                }
            }
            row
        })
        .collect();
    drop(at);
    RowSet {
        columns,
        rows,
        has_more,
    }
}

/// The top-level fields of `documents`, `_id` first and the others as they are first seen,
/// with the type their values share.
pub(crate) fn columns(documents: &[Fields]) -> Vec<Column> {
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut fields: Vec<(&str, Vec<&Value>)> = Vec::new();
    for (name, value) in documents.iter().flatten() {
        let at = *at.entry(name).or_insert_with(|| {
            fields.push((name, Vec::new()));
            fields.len() - 1
        });
        fields[at].1.push(value);
    }
    // Stable, so the others keep their order.
    fields.sort_by_key(|(name, _)| *name != "_id");
    fields
        .into_iter()
        .map(|(name, values)| Column {
            name: name.to_owned(),
            type_name: common_type(values).to_owned(),
        })
        .collect()
}

pub(crate) fn one_column(name: &str, mut values: Vec<Value>, max_rows: usize) -> RowSet {
    let has_more = values.len() > max_rows;
    values.truncate(max_rows);
    let type_name = common_type(&values);
    RowSet {
        rows: values
            .iter()
            .map(|value| vec![value.cell(type_name)])
            .collect(),
        columns: vec![Column {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
        }],
        has_more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(fields: &[(&str, Value)]) -> Fields {
        let field = |(name, value): &(&str, Value)| ((*name).to_owned(), value.clone());
        fields.iter().map(field).collect()
    }

    fn columns_of(set: &RowSet) -> Vec<(&str, &str)> {
        set.columns
            .iter()
            .map(|c| (c.name.as_str(), c.type_name.as_str()))
            .collect()
    }

    #[test]
    fn columns_are_every_field_with_the_id_first() {
        let documents = vec![
            document(&[("b", Value::Int(1)), ("_id", Value::Int(1))]),
            document(&[
                ("_id", Value::Int(2)),
                ("a", Value::String("x".into())),
                ("b", Value::Bool(true)),
            ]),
            document(&[("_id", Value::Int(3)), ("a", Value::Null)]),
        ];
        let set = from_documents(documents, 10);
        let expected = [("_id", "int"), ("b", "mixed"), ("a", "string")];
        assert_eq!(columns_of(&set), expected);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            set.rows,
            [
                vec![some("1"), some("1"), None],
                vec![some("2"), some("true"), some("x")],
                vec![some("3"), None, None],
            ]
        );
        assert!(!set.has_more);
        assert_eq!(from_documents(Vec::new(), 10), RowSet::default());
    }

    #[test]
    fn a_result_is_cut_and_its_columns_are_those_of_the_rows_shown() {
        let documents = vec![
            document(&[("a", Value::Int(1))]),
            document(&[("b", Value::Int(1))]),
        ];
        let set = from_documents(documents, 1);
        assert_eq!(columns_of(&set), [("a", "int")]);
        assert_eq!((set.rows.len(), set.has_more), (1, true));
        let set = one_column("n", vec![Value::Long(1), Value::Long(2)], 1);
        assert_eq!(set.rows, [vec![Some("1".to_owned())]]);
        assert!(set.has_more);
    }

    #[test]
    fn of_a_field_stored_twice_the_first_is_shown() {
        let set = from_documents(
            vec![document(&[("a", Value::Int(1)), ("a", Value::Int(2))])],
            1,
        );
        assert_eq!(set.rows, [vec![Some("1".to_owned())]]);
    }
}

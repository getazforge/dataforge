//! A key's value as the rows of its viewer.

use df_driver_api::{Column, KeyContent, KeyValue, Row, RowSet, StreamEntry};
use df_sql::command_line::shown;

/// The value as a table: the columns depend on its type. A module's type has neither
/// columns nor rows.
pub fn rows(value: &KeyValue) -> RowSet {
    let (columns, rows): (&[&str], Vec<Row>) = match &value.content {
        KeyContent::String(text) => (&["value"], vec![vec![cell(text)]]),
        KeyContent::Hash(fields) => (&["field", "value"], pairs(fields)),
        KeyContent::List(items) => (
            &["index", "value"],
            items
                .iter()
                .enumerate()
                .map(|(index, item)| vec![Some(index.to_string()), cell(item)])
                .collect(),
        ),
        KeyContent::Set(members) => (
            &["member"],
            members.iter().map(|member| vec![cell(member)]).collect(),
        ),
        KeyContent::SortedSet(members) => (
            &["member", "score"],
            members
                .iter()
                .map(|(member, score)| vec![cell(member), Some(score.clone())])
                .collect(),
        ),
        KeyContent::Stream(entries) => (
            &["id", "field", "value"],
            entries.iter().flat_map(entry_rows).collect(),
        ),
        KeyContent::Other(_) => (&[], Vec::new()),
    };
    RowSet {
        columns: columns.iter().map(|name| column(name)).collect(),
        rows,
        has_more: value.has_more,
    }
}

/// Whether what is shown of a hash field is all there is to it: one that is not text would
/// lose its bytes if its shown form were saved.
pub fn editable(value: &[u8]) -> bool {
    std::str::from_utf8(value).is_ok()
}

/// One row per field, as entries of a stream need not have the same ones.
fn entry_rows(entry: &StreamEntry) -> impl Iterator<Item = Row> {
    entry
        .fields
        .iter()
        .map(|(field, value)| vec![Some(entry.id.clone()), cell(field), cell(value)])
}

fn pairs(pairs: &[(Vec<u8>, Vec<u8>)]) -> Vec<Row> {
    pairs
        .iter()
        .map(|(left, right)| vec![cell(left), cell(right)])
        .collect()
}

fn cell(bytes: &[u8]) -> Option<String> {
    Some(shown(bytes).into_owned())
}

fn column(name: &str) -> Column {
    Column {
        name: name.to_owned(),
        type_name: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(content: KeyContent) -> (Vec<String>, Vec<Vec<String>>) {
        let set = rows(&KeyValue {
            content,
            expires_in: None,
            has_more: false,
        });
        let columns = set.columns.into_iter().map(|column| column.name).collect();
        let rows = set.rows.into_iter();
        (
            columns,
            rows.map(|row| row.into_iter().flatten().collect())
                .collect(),
        )
    }

    #[test]
    fn each_type_has_its_columns() {
        let bytes = |text: &str| text.as_bytes().to_vec();
        let (columns, rows) = table(KeyContent::Hash(vec![(bytes("name"), b"\xff".to_vec())]));
        assert_eq!(columns, ["field", "value"]);
        assert_eq!(rows, [["name", "\\xff"]]);
        let (columns, rows) = table(KeyContent::List(vec![bytes("a"), bytes("b")]));
        assert_eq!(columns, ["index", "value"]);
        assert_eq!(rows, [["0", "a"], ["1", "b"]]);
        let (columns, rows) = table(KeyContent::Stream(vec![StreamEntry {
            id: "1-0".to_owned(),
            fields: vec![(bytes("a"), bytes("1")), (bytes("b"), bytes("2"))],
        }]));
        assert_eq!(columns, ["id", "field", "value"]);
        assert_eq!(rows, [["1-0", "a", "1"], ["1-0", "b", "2"]]);
        let (columns, rows) = table(KeyContent::Other("ReJSON-RL".to_owned()));
        assert!(columns.is_empty() && rows.is_empty());
    }

    #[test]
    fn only_text_is_editable() {
        assert!(editable("ñ".as_bytes()));
        assert!(!editable(b"\xff"));
    }
}

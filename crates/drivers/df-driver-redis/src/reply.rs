//! A reply as a result: one column, and a row for each element of an array.

use df_driver_api::{Column, Row, RowSet};
use df_sql::command_line::shown;
use redis::Value;
use serde_json::Value as Json;

pub(crate) fn rows(reply: Value, max_rows: usize) -> RowSet {
    let type_name = type_name(&reply);
    let mut rows: Vec<Row> = match elements(reply) {
        Ok(elements) => elements
            .into_iter()
            // One more than is shown tells that there are more.
            .take(max_rows.saturating_add(1))
            .map(|element| vec![text(element)])
            .collect(),
        Err(single) => vec![vec![text(single)]],
    };
    let has_more = rows.len() > max_rows;
    rows.truncate(max_rows);
    RowSet {
        columns: vec![Column {
            name: "reply".to_owned(),
            type_name: type_name.to_owned(),
        }],
        rows,
        has_more,
    }
}

fn type_name(reply: &Value) -> &'static str {
    match reply {
        Value::Nil => "nil",
        Value::Int(_) => "integer",
        Value::Double(_) => "double",
        Value::Boolean(_) => "boolean",
        Value::Array(_) | Value::Set(_) | Value::Map(_) | Value::Push { .. } => "array",
        Value::Attribute { data, .. } => type_name(data),
        _ => "string",
    }
}

/// The elements of an aggregate reply, or the reply itself when it is a single value. A
/// map gives each key and then its value, as Redis's older protocol does.
fn elements(reply: Value) -> Result<Vec<Value>, Value> {
    match reply {
        Value::Array(items) | Value::Set(items) | Value::Push { data: items, .. } => Ok(items),
        Value::Map(pairs) => Ok(pairs.into_iter().flat_map(<[Value; 2]>::from).collect()),
        Value::Attribute { data, .. } => elements(*data),
        single => Err(single),
    }
}

/// One cell; an array inside an array is written as JSON.
fn text(value: Value) -> Option<String> {
    match elements(value) {
        Ok(items) => Some(Json::Array(items.into_iter().map(json).collect()).to_string()),
        Err(single) => scalar(&single),
    }
}

fn json(value: Value) -> Json {
    match elements(value) {
        Ok(items) => Json::Array(items.into_iter().map(json).collect()),
        Err(Value::Int(number)) => number.into(),
        Err(single) => scalar(&single).map_or(Json::Null, Json::String),
    }
}

fn scalar(value: &Value) -> Option<String> {
    Some(match value {
        Value::Nil => return None,
        Value::Int(number) => number.to_string(),
        Value::BulkString(bytes) => shown(bytes).into_owned(),
        Value::SimpleString(text) | Value::VerbatimString { text, .. } => text.clone(),
        Value::Okay => "OK".to_owned(),
        Value::Double(number) => number.to_string(),
        Value::Boolean(value) => value.to_string(),
        Value::BigNumber(digits) => shown(digits).into_owned(),
        Value::ServerError(err) => crate::error::from_server(err).to_string(),
        // `elements` takes the aggregates; a kind this version does not know is shown as
        // the client prints it.
        other => format!("{other:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bulk(text: &str) -> Value {
        Value::BulkString(text.into())
    }

    fn cells(reply: Value) -> Vec<Option<String>> {
        rows(reply, 10).rows.into_iter().flatten().collect()
    }

    #[test]
    fn a_single_value_is_one_row() {
        let some = |text: &str| vec![Some(text.to_owned())];
        assert_eq!(cells(Value::Int(0)), some("0"));
        assert_eq!(cells(Value::Okay), some("OK"));
        assert_eq!(cells(bulk("a\nb")), some("a\nb"));
        assert_eq!(cells(Value::BulkString(b"\xff".to_vec())), some("\\xff"));
        assert_eq!(cells(Value::Nil), [None]);
    }

    #[test]
    fn an_array_has_a_row_per_element_and_nests_as_json() {
        let entry = Value::Array(vec![bulk("f\""), Value::Int(1), Value::Nil]);
        let reply = Value::Array(vec![bulk("1-0"), Value::Nil, entry]);
        let expected = [
            Some("1-0".to_owned()),
            None,
            Some(r#"["f\"",1,null]"#.to_owned()),
        ];
        assert_eq!(cells(reply), expected);
        assert!(cells(Value::Array(Vec::new())).is_empty());
        let map = Value::Map(vec![(bulk("k"), bulk("v"))]);
        assert_eq!(cells(map), [Some("k".to_owned()), Some("v".to_owned())]);
    }

    #[test]
    fn a_long_array_is_cut() {
        let reply = |len: i64| Value::Array((0..len).map(Value::Int).collect());
        let cut = rows(reply(3), 2);
        assert_eq!((cut.rows.len(), cut.has_more), (2, true));
        let whole = rows(reply(2), 2);
        assert_eq!((whole.rows.len(), whole.has_more), (2, false));
    }
}

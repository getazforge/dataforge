use df_sql::mongo::Value;
use mongodb::bson::raw::CString;
use mongodb::bson::{Binary, Bson, DateTime, Document, Regex, Timestamp, Uuid, oid::ObjectId};

use super::date;

pub(crate) fn document(fields: &[(String, Value)]) -> Result<Document, String> {
    fields
        .iter()
        .map(|(name, value)| Ok((name.clone(), write(value)?)))
        .collect()
}

/// `value` with its own type; the error says which text is not a value of the type it claims.
pub(crate) fn write(value: &Value) -> Result<Bson, String> {
    let not = |text: &str, kind: &str| format!("`{text}` is not {kind}");
    Ok(match value {
        Value::Null => Bson::Null,
        Value::Bool(value) => Bson::Boolean(*value),
        Value::Int(number) => Bson::Int32(*number),
        Value::Long(number) => Bson::Int64(*number),
        Value::Double(number) => Bson::Double(*number),
        Value::Decimal(digits) => {
            Bson::Decimal128(digits.parse().map_err(|_| not(digits, "a decimal"))?)
        }
        Value::String(text) => Bson::String(text.clone()),
        Value::ObjectId(hex) => {
            Bson::ObjectId(ObjectId::parse_str(hex).map_err(|_| not(hex, "an ObjectId"))?)
        }
        Value::Date(text) => {
            let millis = date::millis(text).ok_or_else(|| not(text, "a date"))?;
            Bson::DateTime(DateTime::from_millis(millis))
        }
        Value::Uuid(text) => Bson::from(Uuid::parse_str(text).map_err(|_| not(text, "a UUID"))?),
        Value::Binary { subtype, base64 } => Bson::Binary(
            Binary::from_base64(base64, Some((*subtype).into()))
                .map_err(|_| not(base64, "base64"))?,
        ),
        Value::Regex { pattern, options } => Bson::RegularExpression(regex(pattern, options)?),
        Value::Timestamp { seconds, increment } => Bson::Timestamp(Timestamp {
            time: *seconds,
            increment: *increment,
        }),
        Value::MinKey => Bson::MinKey,
        Value::MaxKey => Bson::MaxKey,
        Value::Array(items) => Bson::Array(items.iter().map(write).collect::<Result<_, _>>()?),
        Value::Object(fields) => Bson::Document(document(fields)?),
    })
}

fn regex(pattern: &str, options: &str) -> Result<Regex, String> {
    let text = |text: String| {
        CString::try_from(text).map_err(|_| "a regular expression cannot hold a NUL".to_owned())
    };
    // BSON stores the options in alphabetical order.
    let mut options: Vec<char> = options.chars().collect();
    options.sort_unstable();
    Ok(Regex {
        pattern: text(pattern.to_owned())?,
        options: text(options.into_iter().collect())?,
    })
}

#[cfg(test)]
mod tests {
    use df_sql::mongo::{MIXED, Value};
    use mongodb::bson::{RawDocumentBuf, doc, rawdoc};

    use super::*;
    use crate::value::fields;

    fn read(document: &Document) -> Vec<(String, Value)> {
        fields(&RawDocumentBuf::try_from(document).unwrap()).unwrap()
    }

    #[test]
    fn every_type_survives_a_cell_and_a_statement() {
        let stored = doc! {
            "bool": true, "int": 5, "long": 5_i64, "large": i64::MAX, "double": 5.0,
            "negative zero": -0.0, "infinity": f64::INFINITY,
            "decimal": "1.10".parse::<mongodb::bson::Decimal128>().unwrap(),
            "string": "a\n\"b\"\u{2028}", "id": ObjectId::from_bytes([7; 12]),
            "date": DateTime::from_millis(1_714_979_289_120),
            "far date": DateTime::from_millis(i64::MIN),
            "uuid": Uuid::from_bytes([9; 16]),
            "short uuid": Binary { subtype: 4.into(), bytes: vec![1, 2] },
            "binary": Binary { subtype: 0.into(), bytes: vec![0, 255, 7, 8] },
            "custom binary": Binary { subtype: 128.into(), bytes: Vec::new() },
            "regex": Regex { pattern: "^a/b".try_into().unwrap(), options: "im".try_into().unwrap() },
            "timestamp": Timestamp { time: u32::MAX, increment: 1 },
            "min": Bson::MinKey, "max": Bson::MaxKey,
            "array": [1, 2_i64, 3.0, Bson::Null, {"x": [DateTime::from_millis(1)]}],
            "object": {"b": 1, "a": {"$ref": "c", "$id": 1}},
        };
        for (name, value) in read(&stored) {
            let original = stored.get(&name).unwrap();
            for column in [value.type_name(), MIXED] {
                let cell = value.cell(column).unwrap();
                let back = Value::from_cell(&cell, column).unwrap_or_else(|err| panic!("{err}"));
                assert_eq!(
                    write(&back).as_ref(),
                    Ok(original),
                    "{name} in {column}: {cell}"
                );
            }
            let filter = format!("db.c.find({{v: {}}})", value.shell());
            let operation = df_sql::mongo::Operation::parse(&filter).unwrap();
            let sent = write(&operation.calls[0].args[0]);
            assert_eq!(
                sent,
                Ok(Bson::from(doc! {"v": original.clone()})),
                "{filter}"
            );
        }
    }

    #[test]
    fn a_type_without_a_value_is_shown_and_never_written_back() {
        let stored = doc! {
            "code": Bson::JavaScriptCode("f()".into()),
            "scoped": Bson::JavaScriptCodeWithScope(mongodb::bson::JavaScriptCodeWithScope {
                code: "g()".into(),
                scope: doc! {"x": 1},
            }),
            "symbol": Bson::Symbol("s".into()),
            "undefined": Bson::Undefined,
        };
        let cells: Vec<_> = read(&stored)
            .iter()
            .map(|(_, value)| value.cell("object").unwrap())
            .collect();
        let expected = [
            r#"{"$code":"f()"}"#,
            r#"{"$code":"g()","$scope":{"x":1}}"#,
            r#"{"$symbol":"s"}"#,
            r#"{"$undefined":true}"#,
        ];
        assert_eq!(cells, expected);
        for cell in cells {
            assert!(Value::from_cell(&cell, "object").is_err(), "{cell}");
        }
    }

    #[test]
    fn a_field_stored_twice_is_read_twice() {
        let mut twice = rawdoc! {"b": 1, "a": 2};
        twice.append(mongodb::bson::raw::cstr!("b"), 3);
        let names: Vec<_> = fields(&twice).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(names, ["b", "a", "b"]);
    }

    #[test]
    fn text_that_is_not_its_type_is_an_error() {
        let binary = |base64: &str| Value::Binary {
            subtype: 0,
            base64: base64.to_owned(),
        };
        let regex = Value::Regex {
            pattern: "a\0".to_owned(),
            options: String::new(),
        };
        for value in [
            Value::Date("2024-02-30".to_owned()),
            Value::Decimal("1.2.3".to_owned()),
            Value::ObjectId("xyz".to_owned()),
            Value::Uuid("xyz".to_owned()),
            binary("*"),
            regex,
        ] {
            let nested = Value::Array(vec![value.clone()]);
            assert!(write(&nested).is_err(), "{value:?}");
        }
    }
}

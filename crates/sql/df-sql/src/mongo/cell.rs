//! Values as the cells of a grid. Documents of one collection can hold different types
//! under one name, so a column has the type its values share, and their plain text; one
//! without a common type is [`MIXED`] and shows each value as a literal.

use super::parse::{Parser, extended, object_id, uuid};
use super::value::{Value, constructor, double};

/// The type of a column whose values share none.
pub const MIXED: &str = "mixed";
/// The type of a column without a value to tell it by; what is typed there says its own.
pub const UNKNOWN: &str = "null";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("`{text}` is not a value of type {type_name}")]
pub struct CellError {
    pub text: String,
    pub type_name: String,
}

/// The type of a column holding `values`; nulls have no say.
pub fn common_type<'v>(values: impl IntoIterator<Item = &'v Value>) -> &'static str {
    let mut types = values
        .into_iter()
        .filter(|value| **value != Value::Null)
        .map(Value::type_name);
    match types.next() {
        None => UNKNOWN,
        Some(first) if types.all(|other| other == first) => first,
        Some(_) => MIXED,
    }
}

impl Value {
    /// The text of a cell in a column of type `column`; `None` for null.
    pub fn cell(&self, column: &str) -> Option<String> {
        Some(match self {
            Self::Null => return None,
            Self::Array(_) | Self::Object(_) => self.json(),
            Self::Double(number) => double(*number),
            Self::Long(number) if column == MIXED && i32::try_from(*number).is_err() => {
                number.to_string()
            }
            Self::Regex { pattern, options } if column == MIXED => constructor(pattern, options),
            _ if column == MIXED => self.shell(),
            Self::Long(number) => number.to_string(),
            Self::String(text)
            | Self::ObjectId(text)
            | Self::Date(text)
            | Self::Uuid(text)
            | Self::Decimal(text) => text.clone(),
            _ => self.shell(),
        })
    }

    /// The value typed as `text` in a column of type `column`: what [`Self::cell`] wrote is
    /// read back as the same value. A number keeps the column's type if it can hold it.
    pub fn from_cell(text: &str, column: &str) -> Result<Self, CellError> {
        let trimmed = text.trim();
        let read = match column {
            "string" => Some(Self::String(text.to_owned())),
            "objectId" => object_id(trimmed),
            "uuid" => uuid(trimmed),
            "date" => date(trimmed),
            "decimal" => decimal(trimmed),
            "int" => literal(trimmed).filter(Self::is_number),
            "long" => match trimmed.parse() {
                Ok(number) => Some(Self::Long(number)),
                Err(_) => literal(trimmed).filter(Self::is_number),
            },
            "double" => match literal(trimmed) {
                Some(value) if value.is_number() => match trimmed.parse() {
                    Ok(number) => Some(Self::Double(number)),
                    // `Long("5")` and the like say their type.
                    Err(_) => Some(value),
                },
                _ => None,
            },
            MIXED | UNKNOWN if is_plain(trimmed) => Some(Self::String(text.to_owned())),
            MIXED | UNKNOWN => literal(trimmed).or_else(|| bare_string(text)),
            _ => literal(trimmed),
        };
        read.ok_or_else(|| CellError {
            text: text.to_owned(),
            type_name: column.to_owned(),
        })
    }

    fn is_number(&self) -> bool {
        matches!(
            self,
            Self::Int(_) | Self::Long(_) | Self::Double(_) | Self::Decimal(_)
        )
    }
}

fn literal(text: &str) -> Option<Value> {
    let mut parser = Parser::new(text).ok()?;
    let value = parser.value().ok()?;
    parser.expect_end().ok()?;
    extended(value)
}

/// Text that a literal would not keep as typed: a path such as `/srv/ana`, which reads as a
/// regular expression, a phone number with its `+`, a code with leading zeros, or more digits
/// than a number holds.
fn is_plain(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let whole = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    text.starts_with(['/', '+']) || (whole && text.parse::<i64>().is_err())
}

/// Text that opens a bracket or a quote was meant as a literal, so it is not taken for a
/// string when it is not one.
fn bare_string(text: &str) -> Option<Value> {
    let literal = text.trim_start().starts_with(['{', '[', '"', '\'']);
    (!literal).then(|| Value::String(text.to_owned()))
}

/// The driver reads the date; this only tells one from other text.
fn date(text: &str) -> Option<Value> {
    let bytes = text.as_bytes();
    let day = bytes.len() >= 10 && bytes[4] == b'-' && bytes[7] == b'-';
    // The milliseconds of a year with four digits are not written so: `2024` is a typing slip.
    let written = -62_167_219_200_000..253_402_300_800_000;
    let far = text.parse::<i64>().is_ok_and(|ms| !written.contains(&ms));
    (day || far).then(|| Value::Date(text.to_owned()))
}

fn decimal(text: &str) -> Option<Value> {
    let named = matches!(text, "NaN" | "Infinity" | "-Infinity");
    let digits = text.contains(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'));
    (named || digits).then(|| Value::Decimal(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Vec<Value> {
        vec![
            Value::Bool(true),
            Value::Int(5),
            Value::Long(5),
            Value::Long(5_000_000_000),
            Value::Double(5.0),
            Value::Double(0.5),
            Value::Double(f64::INFINITY),
            Value::Decimal("1.10".into()),
            Value::String("5".into()),
            Value::String(" a\n".into()),
            Value::ObjectId("0123456789abcdef01234567".into()),
            Value::Date("2024-05-06T07:08:09Z".into()),
            Value::Uuid("00112233-4455-6677-8899-aabbccddeeff".into()),
            Value::Binary {
                subtype: 0,
                base64: "AQI=".into(),
            },
            Value::Regex {
                pattern: "^a".into(),
                options: "i".into(),
            },
            Value::Timestamp {
                seconds: 1,
                increment: 2,
            },
            Value::MinKey,
            Value::Array(vec![Value::Long(1), Value::Double(2.0)]),
            Value::Object(vec![("a".into(), Value::Date("5".into()))]),
        ]
    }

    #[test]
    fn a_cell_is_read_back_as_its_value() {
        for value in values() {
            for column in [value.type_name(), MIXED] {
                let cell = value.cell(column).unwrap();
                assert_eq!(
                    Value::from_cell(&cell, column),
                    Ok(value.clone()),
                    "{cell} in {column}"
                );
            }
        }
    }

    #[test]
    fn a_column_shows_plain_text_when_its_values_share_a_type() {
        let cells = |values: &[Value]| -> Vec<_> {
            let column = common_type(values);
            values.iter().map(|value| value.cell(column)).collect()
        };
        let some = |text: &str| Some(text.to_owned());
        let (five, number) = (Value::String("5".into()), Value::Int(5));
        assert_eq!(cells(&[five.clone(), Value::Null]), [some("5"), None]);
        assert_eq!(cells(std::slice::from_ref(&number)), [some("5")]);
        assert_eq!(cells(&[five, number]), [some("\"5\""), some("5")]);
        assert_eq!(common_type(&[Value::Null]), UNKNOWN);
    }

    #[test]
    fn a_number_keeps_the_columns_type_when_it_can() {
        let read = |text, column| Value::from_cell(text, column).ok();
        assert_eq!(read("9", "int"), Some(Value::Int(9)));
        assert_eq!(read("9", "long"), Some(Value::Long(9)));
        assert_eq!(read("9", "double"), Some(Value::Double(9.0)));
        assert_eq!(read("9.5", "int"), Some(Value::Double(9.5)));
        assert_eq!(read("9.5", "long"), Some(Value::Double(9.5)));
        assert_eq!(read("5000000000", "int"), Some(Value::Long(5_000_000_000)));
    }

    #[test]
    fn text_of_another_type_is_refused_where_the_type_is_known() {
        for (text, column) in [
            ("abc", "int"),
            ("", "double"),
            ("\"5\"", "long"),
            ("yesterday", "date"),
            ("12", "objectId"),
            ("1.x", "decimal"),
            ("[1", "array"),
            ("[1", MIXED),
            ("{\"$code\":\"f\"}", "object"),
        ] {
            assert!(
                Value::from_cell(text, column).is_err(),
                "{text} in {column}"
            );
        }
        let word = Value::from_cell("abc", MIXED);
        assert_eq!(word, Ok(Value::String("abc".into())));
    }

    #[test]
    fn text_a_literal_would_change_stays_text() {
        for column in [MIXED, UNKNOWN] {
            for text in [
                "/srv/ana",
                "/etc/mix",
                "+34600123456",
                "01234",
                "-07",
                "9".repeat(20).as_str(),
            ] {
                assert_eq!(
                    Value::from_cell(text, column),
                    Ok(Value::String(text.into()))
                );
            }
            assert_eq!(Value::from_cell("-7", column), Ok(Value::Int(-7)));
            assert_eq!(Value::from_cell("0", column), Ok(Value::Int(0)));
            let regex = Value::Regex {
                pattern: "^a".into(),
                options: "i".into(),
            };
            assert_eq!(Value::from_cell(r#"RegExp("^a", "i")"#, column), Ok(regex));
        }
    }

    #[test]
    fn a_year_is_not_taken_for_milliseconds() {
        assert!(Value::from_cell("2024", "date").is_err());
        assert!(
            Value::from_cell("ISODate(\"2024\")", MIXED)
                .is_ok_and(|v| matches!(v, Value::String(_)))
        );
        assert!(Value::from_cell("253402300800000", "date").is_ok());
        assert_eq!(
            Value::from_cell("new Date(5)", MIXED),
            Ok(Value::Date("5".into()))
        );
    }
}

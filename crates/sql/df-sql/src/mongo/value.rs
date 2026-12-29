use std::fmt::Write as _;

use super::lexer::{Kind, Lexer, is_word, is_word_start};

/// A BSON value, with the types a document can hold.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i32),
    Long(i64),
    Double(f64),
    /// Its digits: no primitive holds all of them.
    Decimal(String),
    String(String),
    /// 24 hex digits.
    ObjectId(String),
    /// ISO 8601, or milliseconds since 1970 for a year that has no such form.
    Date(String),
    Uuid(String),
    Binary {
        subtype: u8,
        base64: String,
    },
    Regex {
        pattern: String,
        options: String,
    },
    Timestamp {
        seconds: u32,
        increment: u32,
    },
    MinKey,
    MaxKey,
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The type's name, as `$type` takes it where it has one.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Long(_) => "long",
            Self::Double(_) => "double",
            Self::Decimal(_) => "decimal",
            Self::String(_) => "string",
            Self::ObjectId(_) => "objectId",
            Self::Date(_) => "date",
            Self::Uuid(_) => "uuid",
            Self::Binary { .. } => "binData",
            Self::Regex { .. } => "regex",
            Self::Timestamp { .. } => "timestamp",
            Self::MinKey => "minKey",
            Self::MaxKey => "maxKey",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    /// The value as the shell writes it, so that reading it back gives the same type.
    pub fn shell(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(value) => value.to_string(),
            Self::Int(number) => number.to_string(),
            Self::Long(number) => format!("Long(\"{number}\")"),
            // The shell stores a whole number as an int.
            Self::Double(number) if number.fract() == 0.0 => format!("Double({number:?})"),
            Self::Double(number) => double(*number),
            Self::Decimal(digits) => format!("Decimal128({})", quoted(digits)),
            Self::String(text) => quoted(text),
            Self::ObjectId(hex) => format!("ObjectId({})", quoted(hex)),
            Self::Date(date) if date.parse::<i64>().is_ok() => format!("new Date({date})"),
            Self::Date(date) => format!("ISODate({})", quoted(date)),
            Self::Uuid(uuid) => format!("UUID({})", quoted(uuid)),
            Self::Binary { subtype, base64 } => format!("BinData({subtype}, {})", quoted(base64)),
            Self::Regex { pattern, options } => regex(pattern, options),
            Self::Timestamp { seconds, increment } => {
                format!("Timestamp({{t: {seconds}, i: {increment}}})")
            }
            Self::MinKey => "MinKey()".to_owned(),
            Self::MaxKey => "MaxKey()".to_owned(),
            Self::Array(items) => {
                let items: Vec<_> = items.iter().map(Self::shell).collect();
                format!("[{}]", items.join(", "))
            }
            Self::Object(fields) => {
                let fields: Vec<_> = fields
                    .iter()
                    .map(|(name, value)| format!("{}: {}", key(name), value.shell()))
                    .collect();
                format!("{{{}}}", fields.join(", "))
            }
        }
    }

    /// The value as JSON on one line. A type JSON has not is written as MongoDB's
    /// extended JSON does, and a double keeps its point, so an edit loses no type.
    pub fn json(&self) -> String {
        let mut json = String::new();
        self.write_json(&mut json, None);
        json
    }

    /// [`Self::json`], indented.
    pub fn pretty_json(&self) -> String {
        let mut json = String::new();
        self.write_json(&mut json, Some(0));
        json
    }

    /// `indent` is how deep the value is, or `None` to write one line.
    fn write_json(&self, json: &mut String, indent: Option<usize>) {
        match self {
            Self::Array(items) => {
                write_list(json, indent, '[', ']', items, |json, item, indent| {
                    item.write_json(json, indent);
                })
            }
            Self::Object(fields) => write_list(
                json,
                indent,
                '{',
                '}',
                fields,
                |json, (name, value), indent| {
                    json.push_str(&quoted(name));
                    json.push_str(if indent.is_some() { ": " } else { ":" });
                    value.write_json(json, indent);
                },
            ),
            scalar => json.push_str(&scalar.scalar_json()),
        }
    }

    fn scalar_json(&self) -> String {
        match self {
            Self::Long(number) if i32::try_from(*number).is_err() => number.to_string(),
            Self::Long(number) => format!("{{\"$numberLong\":\"{number}\"}}"),
            Self::Double(number) if number.is_finite() => double(*number),
            Self::Double(number) => format!("{{\"$numberDouble\":\"{}\"}}", double(*number)),
            Self::Decimal(digits) => format!("{{\"$numberDecimal\":{}}}", quoted(digits)),
            Self::ObjectId(hex) => format!("{{\"$oid\":{}}}", quoted(hex)),
            Self::Date(date) if date.parse::<i64>().is_ok() => {
                format!("{{\"$date\":{{\"$numberLong\":\"{date}\"}}}}")
            }
            Self::Date(date) => format!("{{\"$date\":{}}}", quoted(date)),
            Self::Uuid(uuid) => format!("{{\"$uuid\":{}}}", quoted(uuid)),
            Self::Binary { subtype, base64 } => format!(
                "{{\"$binary\":{{\"base64\":{},\"subType\":\"{subtype:02x}\"}}}}",
                quoted(base64)
            ),
            Self::Regex { pattern, options } => format!(
                "{{\"$regularExpression\":{{\"pattern\":{},\"options\":{}}}}}",
                quoted(pattern),
                quoted(options)
            ),
            Self::Timestamp { seconds, increment } => {
                format!("{{\"$timestamp\":{{\"t\":{seconds},\"i\":{increment}}}}}")
            }
            Self::MinKey => "{\"$minKey\":1}".to_owned(),
            Self::MaxKey => "{\"$maxKey\":1}".to_owned(),
            // The same in the shell's language and in JSON.
            other => other.shell(),
        }
    }
}

fn write_list<T>(
    json: &mut String,
    indent: Option<usize>,
    open: char,
    close: char,
    items: &[T],
    write: impl Fn(&mut String, &T, Option<usize>),
) {
    json.push(open);
    let inner = indent.map(|depth| depth + 1);
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        break_line(json, inner);
        write(json, item, inner);
    }
    if !items.is_empty() {
        break_line(json, indent);
    }
    json.push(close);
}

fn break_line(json: &mut String, indent: Option<usize>) {
    if let Some(depth) = indent {
        json.push('\n');
        json.push_str(&"  ".repeat(depth));
    }
}

/// Always with a point or an exponent, which is what tells it from a whole number.
pub(super) fn double(number: f64) -> String {
    match number {
        f64::INFINITY => "Infinity".to_owned(),
        f64::NEG_INFINITY => "-Infinity".to_owned(),
        _ => format!("{number:?}"),
    }
}

/// `text` as a string both JSON and the shell read.
pub(super) fn quoted(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');
    for c in text.chars() {
        match c {
            '"' => literal.push_str("\\\""),
            '\\' => literal.push_str("\\\\"),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            '\t' => literal.push_str("\\t"),
            // JavaScript ends a line at the last two.
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                // Writing to a String cannot fail.
                let _ = write!(literal, "\\u{:04x}", u32::from(c));
            }
            c => literal.push(c),
        }
    }
    literal.push('"');
    literal
}

fn key(name: &str) -> String {
    let plain = name.starts_with(is_word_start) && name.chars().all(is_word);
    // In JavaScript this key sets the object's prototype unless it is computed.
    match name {
        "__proto__" => "[\"__proto__\"]".to_owned(),
        _ if plain => name.to_owned(),
        _ => quoted(name),
    }
}

/// A literal when it reads back as the same expression: not one that would be a comment,
/// such as `*a`, or that would not end, such as `[a`. The shell also ends a line at `\r` and
/// at the two separators.
fn regex(pattern: &str, options: &str) -> String {
    let literal = format!("/{pattern}/{options}");
    let same = Kind::Regex {
        pattern: pattern.to_owned(),
        options: options.to_owned(),
    };
    let read = Lexer::new(&literal).next().ok().flatten();
    let whole = read.is_some_and(|token| token.kind == same && token.span.end == literal.len());
    if whole && !pattern.contains(['\r', '\u{2028}', '\u{2029}']) {
        return literal;
    }
    constructor(pattern, options)
}

pub(super) fn constructor(pattern: &str, options: &str) -> String {
    format!("RegExp({}, {})", quoted(pattern), quoted(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_regex_that_is_no_literal_is_constructed() {
        let written = |pattern: &str| {
            let value = Value::Regex {
                pattern: pattern.to_owned(),
                options: "i".to_owned(),
            };
            let text = value.shell();
            assert_eq!(Value::from_cell(&text, "regex"), Ok(value), "{text}");
            text
        };
        assert_eq!(written(r"^\d[/]+$"), r"/^\d[/]+$/i");
        for pattern in ["", "*a", "/a", "a/b", "[a", "a\\", "a\nb", "a\u{2028}b"] {
            assert!(written(pattern).starts_with("RegExp("), "{pattern}");
        }
    }
}

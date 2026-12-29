//! Reading literals: the shell's, with its type constructors, and extended JSON.

use super::SyntaxError;
use super::lexer::{Kind, Lexer, Token};
use super::value::Value;

/// As deep as MongoDB stores documents; it also bounds the reader's own stack.
const MAX_DEPTH: usize = 100;

pub(super) struct Parser<'a> {
    lexer: Lexer<'a>,
    next: Option<Token>,
    /// Where the text ends, for errors about something missing.
    end: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(text: &'a str) -> Result<Self, SyntaxError> {
        let mut lexer = Lexer::new(text);
        Ok(Self {
            next: lexer.next()?,
            lexer,
            end: text.len(),
            depth: 0,
        })
    }

    pub fn at(&self) -> usize {
        self.next.as_ref().map_or(self.end, |t| t.span.start)
    }

    pub fn error<T>(&self, message: impl Into<String>) -> Result<T, SyntaxError> {
        Err(SyntaxError::new(message, self.at()))
    }

    pub fn take(&mut self) -> Result<Option<Kind>, SyntaxError> {
        let next = self.lexer.next()?;
        Ok(std::mem::replace(&mut self.next, next).map(|token| token.kind))
    }

    pub fn is(&self, symbol: char) -> bool {
        matches!(&self.next, Some(token) if token.kind == Kind::Symbol(symbol))
    }

    /// Skips `symbol` if it is next.
    pub fn skip(&mut self, symbol: char) -> Result<bool, SyntaxError> {
        let found = self.is(symbol);
        if found {
            self.take()?;
        }
        Ok(found)
    }

    pub fn expect(&mut self, symbol: char) -> Result<(), SyntaxError> {
        match self.skip(symbol)? {
            true => Ok(()),
            false => self.error(format!("expected `{symbol}`")),
        }
    }

    pub fn expect_end(&self) -> Result<(), SyntaxError> {
        match self.next {
            None => Ok(()),
            Some(_) => self.error("unexpected text after the expression"),
        }
    }

    pub fn value(&mut self) -> Result<Value, SyntaxError> {
        if self.depth == MAX_DEPTH {
            return self.error("the value is nested too deeply");
        }
        self.depth += 1;
        let value = self.any_value();
        self.depth -= 1;
        value
    }

    fn any_value(&mut self) -> Result<Value, SyntaxError> {
        let at = self.at();
        match self.take()? {
            Some(Kind::Text(text)) => Ok(Value::String(text)),
            Some(Kind::Regex { pattern, options }) => Ok(Value::Regex { pattern, options }),
            Some(Kind::Number(text)) => number(&text, at),
            Some(Kind::Symbol(sign @ ('-' | '+'))) => self.signed(sign),
            Some(Kind::Symbol('[')) => Ok(Value::Array(self.list(']')?)),
            Some(Kind::Symbol('{')) => self.object(),
            Some(Kind::Word(word)) => self.word(&word, at),
            Some(Kind::Symbol(_)) | None => Err(SyntaxError::new("expected a value", at)),
        }
    }

    fn signed(&mut self, sign: char) -> Result<Value, SyntaxError> {
        let at = self.at();
        let sign = if sign == '-' { "-" } else { "" };
        match self.take()? {
            Some(Kind::Number(text)) => number(&format!("{sign}{text}"), at),
            Some(Kind::Word(word)) if word == "Infinity" && sign == "-" => {
                Ok(Value::Double(f64::NEG_INFINITY))
            }
            Some(Kind::Word(word)) if word == "Infinity" => Ok(Value::Double(f64::INFINITY)),
            _ => Err(SyntaxError::new("expected a number", at)),
        }
    }

    /// Values up to `close`; the opening bracket is already read.
    pub fn list(&mut self, close: char) -> Result<Vec<Value>, SyntaxError> {
        let mut items = Vec::new();
        while !self.skip(close)? {
            items.push(self.value()?);
            if !self.is(close) {
                self.expect(',')?;
            }
        }
        Ok(items)
    }

    fn object(&mut self) -> Result<Value, SyntaxError> {
        let mut fields: Vec<(String, Value)> = Vec::new();
        while !self.skip('}')? {
            let at = self.at();
            let name = match self.take()? {
                Some(Kind::Text(name) | Kind::Word(name) | Kind::Number(name)) => name,
                Some(Kind::Symbol('[')) => match self.take()? {
                    Some(Kind::Text(name)) => {
                        self.expect(']')?;
                        name
                    }
                    _ => return Err(SyntaxError::new("expected a field name", at)),
                },
                _ => return Err(SyntaxError::new("expected a field name", at)),
            };
            self.expect(':')?;
            let value = self.value()?;
            // As in JavaScript, the last one stands, in the first one's place.
            match fields.iter_mut().find(|(known, _)| *known == name) {
                Some(field) => field.1 = value,
                None => fields.push((name, value)),
            }
            if !self.is('}') {
                self.expect(',')?;
            }
        }
        Ok(Value::Object(fields))
    }

    fn word(&mut self, word: &str, at: usize) -> Result<Value, SyntaxError> {
        let name = match word {
            "null" => return Ok(Value::Null),
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "NaN" => return Ok(Value::Double(f64::NAN)),
            "Infinity" => return Ok(Value::Double(f64::INFINITY)),
            "new" => match self.take()? {
                Some(Kind::Word(name)) => name,
                _ => return Err(SyntaxError::new("expected a type after `new`", at)),
            },
            name => name.to_owned(),
        };
        let args = match self.skip('(')? {
            true => self.list(')')?,
            false if matches!(name.as_str(), "MinKey" | "MaxKey") => Vec::new(),
            false => {
                return Err(SyntaxError::new(
                    format!("`{name}` is not a value DataForge reads"),
                    at,
                ));
            }
        };
        constructed(&name, &args).ok_or_else(|| {
            SyntaxError::new(
                format!("`{name}` with these arguments is not a value DataForge reads"),
                at,
            )
        })
    }
}

/// A number as the shell stores it: an int if it fits, or else a long. One with a point or
/// an exponent is a double.
fn number(text: &str, at: usize) -> Result<Value, SyntaxError> {
    let whole = !text.contains(['.', 'e', 'E']);
    let digits = text.trim_start_matches('-');
    if whole && digits.len() > 1 && digits.starts_with('0') {
        // JavaScript reads some of these in base 8.
        return Err(SyntaxError::new(format!("`{text}` starts with a zero"), at));
    }
    if whole && let Ok(number) = text.parse() {
        return Ok(Value::Int(number));
    }
    if whole && let Ok(number) = text.parse() {
        return Ok(Value::Long(number));
    }
    match text.parse::<f64>() {
        Ok(number) if number.is_finite() => Ok(Value::Double(number)),
        _ => Err(SyntaxError::new(format!("`{text}` is not a number"), at)),
    }
}

fn constructed(name: &str, args: &[Value]) -> Option<Value> {
    Some(match (name, args) {
        ("ObjectId", [Value::String(hex)]) => object_id(hex)?,
        // Digits alone are milliseconds only as a number: in a string they are a year.
        ("ISODate" | "Date", [Value::String(date)]) if date.parse::<i64>().is_err() => {
            Value::Date(date.clone())
        }
        ("Date", [Value::Int(millis)]) => Value::Date(millis.to_string()),
        ("Date", [Value::Long(millis)]) => Value::Date(millis.to_string()),
        ("UUID", [Value::String(text)]) => uuid(text)?,
        ("NumberInt" | "Int32", [value]) => Value::Int(whole(value)?.try_into().ok()?),
        ("NumberLong" | "Long", [value]) => Value::Long(whole(value)?),
        ("Double", [Value::Double(number)]) => Value::Double(*number),
        ("Double", [value]) => Value::Double(digits(value)?.parse().ok()?),
        ("NumberDecimal" | "Decimal128", [value]) => Value::Decimal(digits(value)?),
        ("BinData", [Value::Int(subtype), Value::String(base64)]) => Value::Binary {
            subtype: (*subtype).try_into().ok()?,
            base64: base64.clone(),
        },
        ("RegExp", [Value::String(pattern), options @ ..]) => Value::Regex {
            pattern: pattern.clone(),
            options: match options {
                [] => String::new(),
                [Value::String(options)] => options.clone(),
                _ => return None,
            },
        },
        ("Timestamp", [Value::Object(fields)]) => timestamp(fields)?,
        ("Timestamp", [seconds, increment]) => Value::Timestamp {
            seconds: whole(seconds)?.try_into().ok()?,
            increment: whole(increment)?.try_into().ok()?,
        },
        ("MinKey", []) => Value::MinKey,
        ("MaxKey", []) => Value::MaxKey,
        _ => return None,
    })
}

fn whole(value: &Value) -> Option<i64> {
    digits(value)?.parse().ok()
}

fn digits(value: &Value) -> Option<String> {
    match value {
        Value::Int(number) => Some(number.to_string()),
        Value::Long(number) => Some(number.to_string()),
        Value::Double(number) => Some(format!("{number:?}")),
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

pub(super) fn object_id(hex: &str) -> Option<Value> {
    let valid = hex.len() == 24 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| Value::ObjectId(hex.to_ascii_lowercase()))
}

pub(super) fn uuid(text: &str) -> Option<Value> {
    let dashed = |(at, byte): (usize, u8)| match at {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    };
    let valid = text.len() == 36 && text.bytes().enumerate().all(dashed);
    valid.then(|| Value::Uuid(text.to_ascii_lowercase()))
}

fn timestamp(fields: &[(String, Value)]) -> Option<Value> {
    match fields {
        [(t, seconds), (i, increment)] if t == "t" && i == "i" => Some(Value::Timestamp {
            seconds: whole(seconds)?.try_into().ok()?,
            increment: whole(increment)?.try_into().ok()?,
        }),
        _ => None,
    }
}

/// `value` with extended JSON's objects, such as `{"$oid": "..."}`, read as the types they
/// stand for. `None` for one that stands for a type DataForge cannot write: storing it as
/// an object would change the type.
pub(super) fn extended(value: Value) -> Option<Value> {
    Some(match value {
        Value::Array(items) => {
            Value::Array(items.into_iter().map(extended).collect::<Option<_>>()?)
        }
        Value::Object(fields) => match fields.as_slice() {
            [(name, value)] if name.starts_with('$') => extended_type(name, value)?,
            // `$ref` starts a reference to another document, which is an object.
            [(name, _), ..] if name.starts_with('$') && name != "$ref" => return None,
            _ => Value::Object(
                fields
                    .into_iter()
                    .map(|(name, value)| Some((name, extended(value)?)))
                    .collect::<Option<_>>()?,
            ),
        },
        scalar => scalar,
    })
}

fn extended_type(name: &str, value: &Value) -> Option<Value> {
    let constructor = match (name, value) {
        ("$date", Value::Object(fields)) => match fields.as_slice() {
            [(long, millis)] if long == "$numberLong" => {
                return Some(Value::Date(whole(millis)?.to_string()));
            }
            _ => return None,
        },
        ("$timestamp", Value::Object(fields)) => return timestamp(fields),
        ("$binary", Value::Object(fields)) => return binary(fields),
        ("$regularExpression", Value::Object(fields)) => match fields.as_slice() {
            [(p, pattern), (o, options)] if p == "pattern" && o == "options" => {
                return constructed("RegExp", &[pattern.clone(), options.clone()]);
            }
            _ => return None,
        },
        ("$minKey", _) => return Some(Value::MinKey),
        ("$maxKey", _) => return Some(Value::MaxKey),
        ("$oid", _) => "ObjectId",
        ("$date", _) => "ISODate",
        ("$uuid", _) => "UUID",
        ("$numberInt", _) => "Int32",
        ("$numberLong", _) => "Long",
        ("$numberDouble", _) => "Double",
        ("$numberDecimal", _) => "Decimal128",
        _ => return None,
    };
    constructed(constructor, std::slice::from_ref(value))
}

fn binary(fields: &[(String, Value)]) -> Option<Value> {
    match fields {
        [(b, Value::String(base64)), (s, Value::String(subtype))]
            if b == "base64" && s == "subType" =>
        {
            Some(Value::Binary {
                subtype: u8::from_str_radix(subtype, 16).ok()?,
                base64: base64.clone(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;

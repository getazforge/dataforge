use df_driver_api::DriverError;
use df_sql::mongo::Value;
use mongodb::bson::error::Error;
use mongodb::bson::raw::RawBinaryRef;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{RawArray, RawBsonRef, RawDocument, Uuid};

use super::{Fields, date};
use crate::error;

/// Reads the bytes as they came: through the crate's own `Document` a field stored twice
/// would be lost.
pub(crate) fn fields(document: &RawDocument) -> Result<Fields, DriverError> {
    raw_fields(document).map_err(|err| error::from_bson(&err))
}

fn raw_fields(document: &RawDocument) -> Result<Fields, Error> {
    let field = |field| {
        let (name, value): (&mongodb::bson::raw::CStr, _) = field?;
        Ok((name.as_str().to_owned(), read(value)?))
    };
    document.iter().map(field).collect()
}

pub(super) fn items(array: &RawArray) -> Result<Vec<Value>, Error> {
    array.into_iter().map(|item| read(item?)).collect()
}

/// A type df-sql has no value for becomes an object with a key of extended JSON that df-sql
/// refuses to read back, so an edit cannot turn it into another type.
fn read(value: RawBsonRef<'_>) -> Result<Value, Error> {
    let only = |key: &str, value| Value::Object(vec![(key.to_owned(), value)]);
    let text = |text: &str| Value::String(text.to_owned());
    Ok(match value {
        RawBsonRef::Null => Value::Null,
        RawBsonRef::Boolean(value) => Value::Bool(value),
        RawBsonRef::Int32(number) => Value::Int(number),
        RawBsonRef::Int64(number) => Value::Long(number),
        RawBsonRef::Double(number) => Value::Double(number),
        RawBsonRef::Decimal128(number) => Value::Decimal(number.to_string()),
        RawBsonRef::String(value) => text(value),
        RawBsonRef::ObjectId(id) => Value::ObjectId(id.to_hex()),
        RawBsonRef::DateTime(date) => Value::Date(date::text(date.timestamp_millis())),
        RawBsonRef::Binary(binary) => read_binary(binary),
        RawBsonRef::RegularExpression(regex) => Value::Regex {
            pattern: regex.pattern.as_str().to_owned(),
            options: regex.options.as_str().to_owned(),
        },
        RawBsonRef::Timestamp(timestamp) => Value::Timestamp {
            seconds: timestamp.time,
            increment: timestamp.increment,
        },
        RawBsonRef::MinKey => Value::MinKey,
        RawBsonRef::MaxKey => Value::MaxKey,
        RawBsonRef::Array(array) => Value::Array(items(array)?),
        RawBsonRef::Document(document) => Value::Object(raw_fields(document)?),
        RawBsonRef::JavaScriptCode(code) => only("$code", text(code)),
        RawBsonRef::JavaScriptCodeWithScope(code) => Value::Object(vec![
            ("$code".to_owned(), text(code.code)),
            ("$scope".to_owned(), Value::Object(raw_fields(code.scope)?)),
        ]),
        RawBsonRef::Symbol(symbol) => only("$symbol", text(symbol)),
        RawBsonRef::Undefined => only("$undefined", Value::Bool(true)),
        // The crate shows what the pointer holds only as text.
        RawBsonRef::DbPointer(_) => {
            let pointer = mongodb::bson::Bson::try_from(value)?;
            only("$dbPointer", text(&pointer.to_string()))
        }
    })
}

fn read_binary(binary: RawBinaryRef<'_>) -> Value {
    if binary.subtype == BinarySubtype::Uuid
        && let Ok(bytes) = binary.bytes.try_into()
    {
        return Value::Uuid(Uuid::from_bytes(bytes).to_string());
    }
    Value::Binary {
        subtype: binary.subtype.into(),
        base64: base64(binary.bytes),
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |at: usize| u32::from(chunk.get(at).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for at in 0..4 {
            let digit = (bits >> (18 - 6 * at)) & 63;
            text.push(match at <= chunk.len() {
                true => char::from(DIGITS[digit as usize]),
                false => '=',
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_written_in_base64() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
}

//! Turns binary-format values into the text PostgreSQL itself prints (as `COPY` and
//! `psql` do), which the grid shows and exports write. Common types are decoded
//! exactly; an unknown type shows its name and size instead of failing the query.

mod numeric;

use std::error::Error;
use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use tokio_postgres::Row;
use tokio_postgres::types::{FromSql, Kind, Type};

type DecodeResult = Result<String, Box<dyn Error + Sync + Send>>;

/// `None` is SQL NULL.
pub(crate) fn cell_text(row: &Row, index: usize) -> Option<String> {
    let ty = row.columns()[index].type_();
    match row.try_get::<_, Option<Raw<'_>>>(index) {
        Ok(Some(Raw(bytes))) => Some(to_text(ty, bytes)),
        Ok(None) => None,
        Err(err) => Some(format!("<{}: {err}>", ty.name())),
    }
}

fn to_text(ty: &Type, bytes: &[u8]) -> String {
    decode(ty, bytes).unwrap_or_else(|_| format!("<{} value, {} bytes>", ty.name(), bytes.len()))
}

fn decode(ty: &Type, bytes: &[u8]) -> DecodeResult {
    if let Kind::Domain(base) = ty.kind() {
        return decode(base, bytes);
    }
    if matches!(ty.kind(), Kind::Enum(_)) {
        return utf8(bytes);
    }
    if let Some(text) = infinity(ty, bytes) {
        return Ok(text.to_owned());
    }
    match *ty {
        Type::BOOL => Ok(if bool::from_sql(ty, bytes)? { "t" } else { "f" }.to_owned()),
        Type::INT2 => Ok(i16::from_sql(ty, bytes)?.to_string()),
        Type::INT4 => Ok(i32::from_sql(ty, bytes)?.to_string()),
        Type::INT8 => Ok(i64::from_sql(ty, bytes)?.to_string()),
        Type::OID => Ok(u32::from_sql(ty, bytes)?.to_string()),
        Type::FLOAT4 => Ok(f32::from_sql(ty, bytes)?.to_string()),
        Type::FLOAT8 => Ok(f64::from_sql(ty, bytes)?.to_string()),
        Type::NUMERIC => numeric::to_text(bytes),
        Type::TEXT
        | Type::VARCHAR
        | Type::BPCHAR
        | Type::NAME
        | Type::UNKNOWN
        | Type::JSON
        | Type::XML => utf8(bytes),
        Type::CHAR => Ok(char::from(i8::from_sql(ty, bytes)?.to_ne_bytes()[0]).to_string()),
        // jsonb's binary form is a version byte followed by the JSON text.
        Type::JSONB => utf8(bytes.get(1..).unwrap_or_default()),
        Type::BYTEA => Ok(hex(bytes)),
        Type::UUID => Ok(uuid::Uuid::from_sql(ty, bytes)?.to_string()),
        Type::TID => tid(bytes),
        // The same text PostgreSQL prints (with a space, not ISO's `T`); timestamptz
        // in UTC until the session time zone is applied in the grid.
        Type::DATE => Ok(Date::from_sql(ty, bytes)?.to_string()),
        Type::TIME => Ok(Time::from_sql(ty, bytes)?
            .strftime("%H:%M:%S%.f")
            .to_string()),
        Type::TIMESTAMP => Ok(DateTime::from_sql(ty, bytes)?
            .strftime("%Y-%m-%d %H:%M:%S%.f")
            .to_string()),
        Type::TIMESTAMPTZ => Ok(Timestamp::from_sql(ty, bytes)?
            .strftime("%Y-%m-%d %H:%M:%S%.f+00")
            .to_string()),
        Type::VOID => Ok(String::new()),
        _ => Err("unsupported type".into()),
    }
}

fn utf8(bytes: &[u8]) -> DecodeResult {
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// The infinite dates and timestamps: the two ends of the count, which `jiff` refuses.
fn infinity(ty: &Type, bytes: &[u8]) -> Option<&'static str> {
    let (lowest, highest) = match *ty {
        Type::DATE => {
            let days = i32::from_sql(ty, bytes).ok()?;
            (days == i32::MIN, days == i32::MAX)
        }
        Type::TIMESTAMP | Type::TIMESTAMPTZ => {
            let micros = i64::from_sql(ty, bytes).ok()?;
            (micros == i64::MIN, micros == i64::MAX)
        }
        _ => return None,
    };
    if highest {
        Some("infinity")
    } else {
        lowest.then_some("-infinity")
    }
}

/// A row's physical address, `(block,offset)`: a 4-byte block and a 2-byte offset.
fn tid(bytes: &[u8]) -> DecodeResult {
    match bytes {
        [b0, b1, b2, b3, o0, o1] => {
            let block = u32::from_be_bytes([*b0, *b1, *b2, *b3]);
            let offset = u16::from_be_bytes([*o0, *o1]);
            Ok(format!("({block},{offset})"))
        }
        _ => Err("a tid is 6 bytes".into()),
    }
}

/// The same `\x` hex form PostgreSQL prints by default.
fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 + bytes.len() * 2);
    text.push_str("\\x");
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// The raw bytes of any value, so that decoding failures stay per cell.
struct Raw<'a>(&'a [u8]);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(raw))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_common_scalars() {
        assert_eq!(to_text(&Type::INT4, &42i32.to_be_bytes()), "42");
        assert_eq!(to_text(&Type::BOOL, &[1]), "t");
        assert_eq!(to_text(&Type::TEXT, b"paid"), "paid");
        assert_eq!(to_text(&Type::JSONB, b"\x01{\"a\": 1}"), "{\"a\": 1}");
        assert_eq!(to_text(&Type::BYTEA, &[0xde, 0xad]), "\\xdead");
        assert_eq!(to_text(&Type::TID, &[0, 0, 1, 0, 0, 7]), "(256,7)");
    }

    #[test]
    fn infinite_dates_and_timestamps_read_as_postgres_prints_them() {
        for (ty, lowest, highest) in [
            (
                Type::DATE,
                i32::MIN.to_be_bytes().to_vec(),
                i32::MAX.to_be_bytes().to_vec(),
            ),
            (
                Type::TIMESTAMP,
                i64::MIN.to_be_bytes().to_vec(),
                i64::MAX.to_be_bytes().to_vec(),
            ),
            (
                Type::TIMESTAMPTZ,
                i64::MIN.to_be_bytes().to_vec(),
                i64::MAX.to_be_bytes().to_vec(),
            ),
        ] {
            assert_eq!(to_text(&ty, &lowest), "-infinity", "{ty}");
            assert_eq!(to_text(&ty, &highest), "infinity", "{ty}");
        }
    }

    #[test]
    fn unknown_types_show_name_and_size() {
        assert_eq!(to_text(&Type::INET, &[1, 2, 3]), "<inet value, 3 bytes>");
    }
}

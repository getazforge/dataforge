//! What SQL Server changes in silence: it rounds a number or a time to fit its column,
//! drops the time a `date` is given and the offset a column without a time zone is given,
//! and with some session settings cuts a text that is too long, as it always does with
//! the spaces that end one.

use std::borrow::Cow;

use df_driver_api::Engine;

use crate::import::exact::{clock, declared, fraction_digits, is_midnight};
use crate::transfer::Class;

/// The fraction digits of a time whose type declares none.
const TIME_DIGITS: i64 = 7;

#[derive(Clone, Copy, Debug)]
pub(in crate::import) enum Takes {
    /// Numbers of at most this many fraction digits.
    Fraction(i64),
    /// `datetimeoffset`: times of at most this many fraction digits.
    Zoned(i64),
    /// `time` and `datetime2`: such a time, with no offset.
    Zoneless(i64),
    /// `datetime`, which counts in three hundredths of a second.
    DateTime,
    /// `smalldatetime`, which has no seconds.
    Minute,
    Date,
    /// Text of at most `length`: characters, or UTF-16 units for the `n` types. The
    /// spaces that end a `padded` one are not part of its value.
    Text {
        length: usize,
        utf16: bool,
        padded: bool,
    },
    Any,
}

impl Takes {
    pub fn of(type_name: &str) -> Self {
        let base = type_name.split('(').next().unwrap_or_default();
        match Class::of(Engine::SqlServer, type_name) {
            Class::Decimal(Some((_, scale))) => Self::Fraction(scale.into()),
            Class::Date => Self::Date,
            Class::Time | Class::DateTime | Class::Instant => match base {
                "datetime" => Self::DateTime,
                "smalldatetime" => Self::Minute,
                "datetimeoffset" => Self::Zoned(declared(type_name).unwrap_or(TIME_DIGITS)),
                _ => Self::Zoneless(declared(type_name).unwrap_or(TIME_DIGITS)),
            },
            Class::Chars(length) => Self::Text {
                length: length as usize,
                utf16: base.starts_with('n'),
                padded: matches!(base, "char" | "nchar"),
            },
            _ => Self::Any,
        }
    }

    /// Whether the server stores `text` as it is, or refuses it by itself.
    pub fn keeps(self, text: &str) -> bool {
        match self {
            Self::Zoneless(_) | Self::DateTime | Self::Minute if has_offset(text) => false,
            Self::Fraction(digits) => fraction_digits(text) <= digits,
            Self::Zoned(digits) | Self::Zoneless(digits) => {
                time_of(text).is_none_or(|time| fraction_digits(&time) <= digits)
            }
            Self::DateTime => time_of(text).is_none_or(|time| {
                let digits = fraction_digits(&time);
                // Of the milliseconds, only those ending in 0, 3 or 7 are kept.
                let third = || time.split_once('.').and_then(|(_, f)| f.chars().nth(2));
                digits < 3 || digits == 3 && matches!(third(), Some('3' | '7'))
            }),
            Self::Minute => time_of(text).is_none_or(|time| {
                let seconds = time.split(':').nth(2);
                seconds.is_none_or(|s| !s.bytes().any(|b| matches!(b, b'1'..=b'9')))
            }),
            Self::Date => time_of(text).is_none_or(|time| is_midnight(&time)),
            Self::Text {
                length,
                utf16,
                padded,
            } => {
                let text = if padded {
                    text.trim_end_matches(' ')
                } else {
                    text
                };
                let size = if utf16 {
                    text.encode_utf16().count()
                } else {
                    // A lower bound for its bytes: the server refuses the rest itself.
                    text.chars().count()
                };
                size <= length
            }
            Self::Any => true,
        }
    }
}

/// Whether `text` ends in a time zone offset, as SQL Server reads one: `Z`, or a sign, the
/// hours and a colon before the minutes, with or without spaces between them.
fn has_offset(text: &str) -> bool {
    let text = text.trim_end();
    let hours_and_sign = text.rsplit_once(':').map(|(head, _)| {
        head.trim_end()
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end()
    });
    text.ends_with(['Z', 'z']) || hours_and_sign.is_some_and(|head| head.ends_with(['+', '-']))
}

/// The time of day in `text`, with its milliseconds after a point.
fn time_of(text: &str) -> Option<Cow<'_, str>> {
    let time = clock(text).or_else(|| hour_alone(text))?;
    // An offset has a colon of its own.
    let end = time.find(['+', '-', 'Z', 'z']).unwrap_or(time.len());
    // SQL Server also takes `10:00:00:5`, which is five milliseconds.
    let Some((colon, _)) = time[..end].match_indices(':').nth(2) else {
        return Some(time.into());
    };
    let millis = &time[colon + 1..];
    let digits = millis.find(|c: char| !c.is_ascii_digit());
    let (millis, rest) = millis.split_at(digits.unwrap_or(millis.len()));
    Some(format!("{}.{millis:0>3}{rest}", &time[..colon]).into())
}

/// An hour with no colon, such as the `10AM` of `Jan 2 2025 10AM`.
fn hour_alone(text: &str) -> Option<&str> {
    let text = text.trim();
    let halves = ["am", "pm"];
    let (hour, half) = text.split_at_checked(text.len().checked_sub(2)?)?;
    if !halves.iter().any(|h| half.eq_ignore_ascii_case(h)) {
        return None;
    }
    let start = hour
        .trim_end()
        .trim_end_matches(|c: char| c.is_ascii_digit());
    Some(&text[start.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_the_server_would_change_is_told() {
        let kept = [
            ("decimal(5,2)", "1.500"),
            ("money", "1,000.0001"),
            ("float", "0.12345678901234567890"),
            ("date", "2025-01-02"),
            ("date", "2025-01-02T00:00:00Z"),
            ("date", "Jan 2 2025 12AM"),
            ("datetime2(0)", "2025-01-02 10:00:00"),
            ("datetime2(7)", "2025-01-02 10:00:00.1234567"),
            ("datetimeoffset(3)", "2025-01-02 10:00:00.120+02:00"),
            ("datetimeoffset(0)", "2025-01-02T10:00:00Z"),
            ("datetimeoffset(0)", "2025-01-02 10:00:00 -05:00"),
            ("time(3)", "10:00:00:5"),
            ("time", "2025-01-02 10:00:00"),
            ("datetime", "2025-01-02 10:00:00.003"),
            ("datetime", "2025-01-02 10:00:00.120"),
            ("datetime", "2025-01-02 10:00:00:7"),
            ("smalldatetime", "2025-01-02 10:01"),
            ("smalldatetime", "2025-01-02 10:01:00.000"),
            ("varchar(3)", "ñññ"),
            ("nvarchar(3)", "a😀"),
            ("char(3)", "abc   "),
            ("nvarchar(max)", "abcd"),
        ];
        for (type_name, text) in kept {
            assert!(Takes::of(type_name).keeps(text), "{type_name} {text}");
        }
        let changed = [
            ("decimal(5,2)", "1.005"),
            ("numeric(5,0)", "1.5"),
            ("money", "$1.00005"),
            ("smallmoney", "1.00005"),
            ("date", "2025-01-02 10:00"),
            ("date", "Jan 2 2025 10AM"),
            ("date", "2025-01-02 10 PM"),
            ("datetime2(0)", "2025-01-02 10:00:00.6"),
            ("datetime2(0)", "2025-01-02 10:00:00:600"),
            ("datetimeoffset(0)", "2025-01-02 10:00:00.6+02:00"),
            ("datetime2(0)", "2025-01-02 10:00:00 +02:30"),
            ("datetime2(7)", "2025-01-02T10:00:00Z"),
            ("datetime2(3)", "2025-01-02 10:00:00-05:00"),
            ("datetime2", "2025-01-02 10AM - 5 : 0 "),
            ("datetime2", "2025-01-02Z"),
            ("datetime", "2025-01-02T10:00:00Z"),
            ("datetime", "2025-01-02 10:00:00 -05:00"),
            ("smalldatetime", "2025-01-02T10:00:00Z"),
            ("smalldatetime", "2025-01-02 10:00 -05:00"),
            ("time(2)", "10:00:00:5"),
            ("time(0)", "10:00:00+02:00"),
            ("time(3)", "10:00:00 -05:00"),
            ("time", "10:00Z"),
            ("time", "10:00 Z"),
            ("datetime", "2025-01-02 10:00:00.005"),
            ("datetime", "2025-01-02 23:59:59.999"),
            ("datetime", "2025-01-02 10:00:00:5"),
            ("smalldatetime", "2025-01-02 10:00:30"),
            ("smalldatetime", "2025-01-02 10:00:00.5"),
            ("varchar(3)", "abcd"),
            ("varchar(3)", "ab  "),
            ("nvarchar(3)", "a😀b"),
            ("nchar(3)", "abcd"),
        ];
        for (type_name, text) in changed {
            assert!(!Takes::of(type_name).keeps(text), "{type_name} {text}");
        }
    }
}

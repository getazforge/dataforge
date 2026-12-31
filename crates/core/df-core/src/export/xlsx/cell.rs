//! What a value is in a cell. A cell holds a double: a number of more digits than it
//! shows, or a time finer than it tells apart, stays text.

use std::fmt::Display;
use std::str::FromStr;

use jiff::civil::{Date, DateTime, Time, date};

use crate::transfer::Class;

/// Significant digits a cell shows, all of which a double keeps.
const DIGITS: usize = 15;
const MICROS_PER_DAY: i64 = 86_400_000_000;

#[derive(Debug, PartialEq)]
pub(super) enum Cell {
    Number(f64),
    Bool(bool),
    /// A date, a time or both, as days, and how it is shown.
    Moment {
        serial: f64,
        pattern: String,
    },
    Text,
}

/// The characters a column of dates or times needs.
pub(super) fn width(class: Class) -> Option<f64> {
    match class {
        Class::Date | Class::Time => Some(13.),
        Class::DateTime => Some(24.),
        Class::Instant => Some(30.),
        _ => None,
    }
}

pub(super) fn of(class: Class, text: &str) -> Cell {
    let cell = match class {
        Class::Bool => match text {
            "t" | "true" | "1" => Some(Cell::Bool(true)),
            "f" | "false" | "0" => Some(Cell::Bool(false)),
            _ => None,
        },
        Class::SmallInt | Class::Int | Class::BigInt | Class::UnsignedBig | Class::Decimal(_) => {
            number(text, true)
        }
        // Already a double, however many digits it takes to write it.
        Class::Real | Class::Double => number(text, false),
        Class::Date | Class::Time | Class::DateTime | Class::Instant => moment(text),
        _ => None,
    };
    cell.unwrap_or(Cell::Text)
}

fn number(text: &str, exact: bool) -> Option<Cell> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_matches('0');
    if exact && digits.len() > DIGITS {
        return None;
    }
    let number: f64 = text.parse().ok()?;
    // Neither infinite nor so small that it became 0.
    (number.is_normal() || digits.is_empty() && number == 0.).then_some(Cell::Number(number))
}

/// The text decides between a date, a time and both: SQLite keeps any of them in a column
/// of either. An offset, which a cell has no place for, goes to the pattern.
fn moment(text: &str) -> Option<Cell> {
    // Past the dashes of the date.
    let zone = text
        .get(10..)
        .and_then(|rest| rest.find(['+', '-', 'Z']))
        .map_or(text.len(), |at| at + 10);
    let (clock, zone) = text.split_at(zone);
    let clock = clock.trim_end().replacen(' ', "T", 1);
    let clock = match clock.split_once('.') {
        Some((whole, fraction)) => match fraction.trim_end_matches('0') {
            "" => whole.to_owned(),
            fraction => format!("{whole}.{fraction}"),
        },
        None => clock,
    };

    let first = date(1899, 12, 30);
    let (mut pattern, at) = if let Some(day) = parsed::<Date>(&clock) {
        ("yyyy-mm-dd".to_owned(), day.at(0, 0, 0, 0))
    } else if let Some(time) = parsed::<Time>(&clock) {
        ("hh:mm:ss".to_owned(), first.to_datetime(time))
    } else {
        let at = parsed::<DateTime>(&clock)?;
        ("yyyy-mm-dd hh:mm:ss".to_owned(), at)
    };
    let nanos = at.duration_since(first.at(0, 0, 0, 0)).as_nanos();
    let micros = i64::try_from(nanos / 1_000).ok()?;
    if at.date() != first && at.date() < date(1900, 1, 1) || nanos % 1_000 != 0 {
        return None;
    }
    // Excel counts a 29 February 1900 that never was.
    let early = at.date() != first && at.date() < date(1900, 3, 1);
    let micros = micros - if early { MICROS_PER_DAY } else { 0 };
    let serial = micros as f64 / MICROS_PER_DAY as f64;
    if (serial * MICROS_PER_DAY as f64).round() as i64 != micros {
        return None;
    }

    if clock.contains('.') {
        pattern.push_str(".000");
    }
    if !zone.is_empty() {
        let plain = |c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | ':' | 'Z');
        if !zone.chars().all(plain) {
            return None;
        }
        pattern.push_str(&format!("\"{zone}\""));
    }
    Some(Cell::Moment { serial, pattern })
}

/// `text`, when it is just how a `T` is written: the parser alone takes more.
fn parsed<T: FromStr + Display>(text: &str) -> Option<T> {
    let value: T = text.parse().ok()?;
    (value.to_string() == text).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_one_while_a_cell_shows_it_whole() {
        let exact = Class::Decimal(None);
        for (class, text, number) in [
            (Class::Int, "-42", Some(-42.)),
            (exact, "0.00", Some(0.)),
            (exact, "1234567890123.45", Some(1_234_567_890_123.45)),
            (Class::BigInt, "1000000000000000000", Some(1e18)),
            (Class::BigInt, "9223372036854775807", None),
            (exact, "0.1234567890123456", None),
            (exact, "NaN", None),
            (Class::Double, "0.30000000000000004", Some(0.1 + 0.2)),
            (Class::Double, "Infinity", None),
            (Class::Double, "1e-400", None),
            (Class::Int, "x", None),
            (Class::Text, "42", None),
        ] {
            let expected = number.map_or(Cell::Text, Cell::Number);
            assert_eq!(of(class, text), expected, "{text}");
        }
    }

    #[test]
    fn a_bool_reads_the_values_of_every_engine() {
        for (text, value) in [("t", true), ("1", true), ("false", false), ("0", false)] {
            assert_eq!(of(Class::Bool, text), Cell::Bool(value));
        }
        assert_eq!(of(Class::Bool, "maybe"), Cell::Text);
    }

    #[test]
    fn a_moment_keeps_its_fraction_and_its_offset() {
        for (text, serial, pattern) in [
            ("1900-01-01", 1., "yyyy-mm-dd"),
            ("1900-03-01", 61., "yyyy-mm-dd"),
            ("2024-05-06", 45_418., "yyyy-mm-dd"),
            ("18:00:00.0000000", 0.75, "hh:mm:ss"),
            ("2024-05-06 06:00:00", 45_418.25, "yyyy-mm-dd hh:mm:ss"),
            (
                "2024-05-06T06:00:00Z",
                45_418.25,
                "yyyy-mm-dd hh:mm:ss\"Z\"",
            ),
            (
                "2024-05-06 06:00:00.500000-04",
                45_418.25 + 0.5 / 86_400.,
                "yyyy-mm-dd hh:mm:ss.000\"-04\"",
            ),
            (
                "2024-05-06 06:00:00.0000000 +05:30",
                45_418.25,
                "yyyy-mm-dd hh:mm:ss\"+05:30\"",
            ),
        ] {
            let pattern = pattern.to_owned();
            assert_eq!(
                of(Class::Instant, text),
                Cell::Moment { serial, pattern },
                "{text}"
            );
        }
    }

    #[test]
    fn a_moment_no_cell_holds_is_text() {
        for text in [
            "infinity",
            "-infinity",
            "0044-03-15 BC",
            "1899-12-31",
            "0000-00-00",
            "24:00:00",
            "-01:00:00",
            "838:59:59",
            "2024-05-06 06:00",
            "2024-05-06 06:00:00.1234567",
            "9999-12-31 23:59:59.999999",
            "20240506",
            "ñandú ñandú ñandú",
        ] {
            assert_eq!(of(Class::DateTime, text), Cell::Text, "{text}");
        }
    }
}

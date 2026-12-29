//! The settings with a few named values, and how the grid shows dates and numbers.

use std::borrow::Cow;

use df_sql::format::{ColumnBreaks, KeywordCase};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Dark or light as the desktop is, and changes with it.
    #[default]
    System,
    Dark,
    Light,
}

/// How much room rows take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

// How the formatter's choices are named in the file.
#[derive(Serialize, Deserialize)]
#[serde(remote = "KeywordCase", rename_all = "snake_case")]
pub(super) enum KeywordCaseShape {
    Lower,
    Upper,
    AsWritten,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ColumnBreaks", rename_all = "snake_case")]
pub(super) enum ColumnBreaksShape {
    Never,
    AfterComma,
    BeforeComma,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateFormat {
    /// `2026-12-31`, as the servers send it.
    #[default]
    Iso,
    /// `31/12/2026`.
    DayFirst,
    /// `12/31/2026`.
    MonthFirst,
}

impl DateFormat {
    /// `text` with the date it starts with written this way. A time after it stays, and
    /// so does anything that is not such a date.
    pub fn show(self, text: &str) -> Cow<'_, str> {
        let Some((year, month, day, rest)) = date(text).filter(|_| self != Self::Iso) else {
            return text.into();
        };
        match self {
            Self::MonthFirst => format!("{month}/{day}/{year}{rest}").into(),
            Self::DayFirst | Self::Iso => format!("{day}/{month}/{year}{rest}").into(),
        }
    }
}

/// The year, month and day `text` starts with, and what follows them.
fn date(text: &str) -> Option<(&str, &str, &str, &str)> {
    let (date, rest) = text.split_at_checked(10)?;
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let year = date.get(..4).filter(|part| digits(part))?;
    let month = date.get(5..7).filter(|part| digits(part))?;
    let day = date.get(8..).filter(|part| digits(part))?;
    let dashes = date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-';
    let ends = rest.is_empty() || rest.starts_with([' ', 'T']);
    (dashes && ends).then_some((year, month, day, rest))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberFormat {
    /// `1234.5`, as the servers send it.
    #[default]
    Plain,
    /// `1,234.5`.
    Comma,
    /// `1.234,5`.
    Point,
}

impl NumberFormat {
    /// `text` with its thousands apart. Anything but digits with a sign and a decimal
    /// point, such as `NaN` or an exponent, stays as it is.
    pub fn show(self, text: &str) -> Cow<'_, str> {
        let (thousands, decimal) = match self {
            Self::Plain => return text.into(),
            Self::Comma => (',', '.'),
            Self::Point => ('.', ','),
        };
        let unsigned = text.strip_prefix('-').unwrap_or(text);
        let (whole, fraction) = match unsigned.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (unsigned, None),
        };
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !fraction.is_none_or(digits) {
            return text.into();
        }
        let mut shown = String::from(if unsigned.len() < text.len() { "-" } else { "" });
        for (position, digit) in whole.chars().enumerate() {
            if position > 0 && (whole.len() - position).is_multiple_of(3) {
                shown.push(thousands);
            }
            shown.push(digit);
        }
        if let Some(fraction) = fraction {
            shown.push(decimal);
            shown.push_str(fraction);
        }
        shown.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_reordered_and_their_time_stays() {
        for (text, day_first, month_first) in [
            ("2026-12-31", "31/12/2026", "12/31/2026"),
            (
                "2026-12-31 10:20:30.5+00",
                "31/12/2026 10:20:30.5+00",
                "12/31/2026 10:20:30.5+00",
            ),
            ("2026-12-31T10:20", "31/12/2026T10:20", "12/31/2026T10:20"),
        ] {
            assert_eq!(DateFormat::Iso.show(text), text);
            assert_eq!(DateFormat::DayFirst.show(text), day_first);
            assert_eq!(DateFormat::MonthFirst.show(text), month_first);
        }
    }

    #[test]
    fn what_is_no_date_stays() {
        for text in [
            "",
            "10:20:30",
            "infinity",
            "12026-12-31",
            "2026-12-310",
            "ñandúñandú",
        ] {
            assert_eq!(DateFormat::DayFirst.show(text), text);
        }
    }

    #[test]
    fn thousands_are_set_apart() {
        for (text, comma, point) in [
            ("0", "0", "0"),
            ("999", "999", "999"),
            ("-1000", "-1,000", "-1.000"),
            ("1234567.8901", "1,234,567.8901", "1.234.567,8901"),
        ] {
            assert_eq!(NumberFormat::Plain.show(text), text);
            assert_eq!(NumberFormat::Comma.show(text), comma);
            assert_eq!(NumberFormat::Point.show(text), point);
        }
    }

    #[test]
    fn what_is_no_plain_number_stays() {
        for text in [
            "",
            "-",
            "NaN",
            "Infinity",
            "1e10",
            "$1,234.50",
            "12.",
            "1.2.3",
        ] {
            assert_eq!(NumberFormat::Comma.show(text), text);
        }
    }
}

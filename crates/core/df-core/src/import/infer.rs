//! Proposes a column type for a new table from the values a file holds.

use df_driver_api::Engine;

/// The fraction digits of a new SQL Server `decimal` column, and the digits left for the
/// whole part. A bare `decimal` there keeps no fraction at all.
const MSSQL_SCALE: usize = 10;
const MSSQL_WHOLE_DIGITS: usize = 38 - MSSQL_SCALE;

/// The types a new table's columns can be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlType {
    Integer,
    Bigint,
    Numeric,
    Boolean,
    Date,
    Text,
}

impl SqlType {
    pub fn name(self, engine: Engine) -> &'static str {
        if engine == Engine::SqlServer {
            return match self {
                Self::Integer => "int",
                Self::Bigint => "bigint",
                Self::Numeric => "decimal(38,10)",
                Self::Boolean => "bit",
                Self::Date => "date",
                Self::Text => "nvarchar(max)",
            };
        }
        match self {
            Self::Integer => "integer",
            Self::Bigint => "bigint",
            Self::Numeric => "numeric",
            Self::Boolean => "boolean",
            Self::Date => "date",
            Self::Text => "text",
        }
    }

    /// The narrowest type of `engine` every non-NULL value fits; text when none is given.
    pub fn of<'a>(engine: Engine, values: impl IntoIterator<Item = &'a str>) -> Self {
        let mut candidates = [
            Self::Integer,
            Self::Bigint,
            Self::Numeric,
            Self::Boolean,
            Self::Date,
        ]
        .to_vec();
        let mut seen = false;
        for value in values {
            seen = true;
            candidates.retain(|t| t.accepts(engine, value));
        }
        match (seen, candidates.first()) {
            (true, Some(narrowest)) => *narrowest,
            _ => Self::Text,
        }
    }

    fn accepts(self, engine: Engine, value: &str) -> bool {
        match self {
            Self::Integer => value.parse::<i32>().is_ok(),
            Self::Bigint => value.parse::<i64>().is_ok(),
            Self::Numeric => is_decimal(value) && (engine != Engine::SqlServer || fits(value)),
            Self::Boolean => boolean(value).is_some(),
            Self::Date => is_date(value),
            Self::Text => true,
        }
    }
}

/// The truth value of the words a boolean column is proposed for.
pub(super) fn boolean(value: &str) -> Option<bool> {
    let is = |words: [&str; 2]| words.iter().any(|w| value.eq_ignore_ascii_case(w));
    if is(["true", "t"]) {
        Some(true)
    } else {
        is(["false", "f"]).then_some(false)
    }
}

/// Whether the decimal `value` fits a new SQL Server column without being rounded.
fn fits(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    whole.len() <= MSSQL_WHOLE_DIGITS && fraction.len() <= MSSQL_SCALE
}

/// Digits with an optional sign and fractional part, as PostgreSQL prints a numeric.
fn is_decimal(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(whole) && digits(fraction)
}

/// `YYYY-MM-DD` with a month and day in range (the server still checks the calendar).
fn is_date(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let number = |s: &str, len: usize| {
        (s.len() == len && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    matches!(
        parts.as_slice(),
        [y, m, d] if number(y, 4).is_some()
            && number(m, 2).is_some_and(|m| (1..=12).contains(&m))
            && number(d, 2).is_some_and(|d| (1..=31).contains(&d))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of<const N: usize>(values: [&str; N]) -> SqlType {
        SqlType::of(Engine::Postgres, values)
    }

    #[test]
    fn a_decimal_sql_server_would_round_stays_text() {
        let of = |value| SqlType::of(Engine::SqlServer, [value]);
        assert_eq!(of("2.50"), SqlType::Numeric);
        assert_eq!(of("0.12345678901"), SqlType::Text);
        assert_eq!(of("12345678901234567890123456789.5"), SqlType::Text);
    }

    #[test]
    fn picks_the_narrowest_type() {
        assert_eq!(of(["1", "2", "-3"]), SqlType::Integer);
        assert_eq!(of(["1", "9999999999"]), SqlType::Bigint);
        assert_eq!(of(["1", "2.50"]), SqlType::Numeric);
        assert_eq!(of(["true", "F"]), SqlType::Boolean);
        assert_eq!(of(["2025-01-05", "2025-02-10"]), SqlType::Date);
        assert_eq!(of(["2025-13-01"]), SqlType::Text);
        assert_eq!(of(["Ana", "1"]), SqlType::Text);
        assert_eq!(of([]), SqlType::Text);
    }
}

//! Proposes the columns of a new table from the values a file holds.

use df_driver_api::Engine;

use super::reader::Record;
use super::sqlite;
use crate::affinity::Affinity;

/// The fraction digits of a new `decimal(38,10)` column, and the digits left for the whole
/// part. On SQL Server and MySQL a bare `decimal` keeps no fraction at all.
const DECIMAL_SCALE: usize = 10;
const DECIMAL_WHOLE_DIGITS: usize = 38 - DECIMAL_SCALE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposedColumn {
    pub name: String,
    pub sql_type: SqlType,
}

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
        if engine.speaks_mysql() {
            return match self {
                Self::Integer => "int",
                Self::Bigint => "bigint",
                Self::Numeric => "decimal(38,10)",
                Self::Boolean => "boolean",
                Self::Date => "date",
                // Its `text` ends at 64 KB.
                Self::Text => "longtext",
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
            Self::Numeric => {
                let bounded = engine == Engine::SqlServer || engine.speaks_mysql();
                let rounded = engine == Engine::Sqlite
                    && !sqlite::keeps(Affinity::of(self.name(engine)), value);
                is_decimal(value) && (!bounded || fits(value)) && !rounded
            }
            Self::Boolean => boolean(value).is_some(),
            Self::Date => is_date(value),
            Self::Text => true,
        }
    }
}

/// Those the file gives, or `column1`, ... for its widest record.
fn column_names(names: Option<Vec<String>>, records: &[Record]) -> Vec<String> {
    names.unwrap_or_else(|| {
        let width = records.iter().map(|r| r.fields.len()).max().unwrap_or(0);
        (1..=width).map(|ix| format!("column{ix}")).collect()
    })
}

pub(super) fn propose(
    engine: Engine,
    names: Option<Vec<String>>,
    sample: &[Record],
) -> Vec<ProposedColumn> {
    column_names(names, sample)
        .into_iter()
        .enumerate()
        .map(|(ix, name)| ProposedColumn {
            sql_type: SqlType::of(
                engine,
                sample.iter().filter_map(|r| r.fields.get(ix)?.as_deref()),
            ),
            name,
        })
        .collect()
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

/// Whether the decimal `value` fits a new `decimal` column without being rounded.
fn fits(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    whole.len() <= DECIMAL_WHOLE_DIGITS && fraction.len() <= DECIMAL_SCALE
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
    fn a_decimal_that_would_be_rounded_stays_text() {
        for engine in [Engine::SqlServer, Engine::MySql, Engine::MariaDb] {
            let of = |value| SqlType::of(engine, [value]);
            assert_eq!(of("2.50"), SqlType::Numeric);
            assert_eq!(of("0.12345678901"), SqlType::Text);
            assert_eq!(of("12345678901234567890123456789.5"), SqlType::Text);
        }
        let of = |value| SqlType::of(Engine::Sqlite, [value]);
        assert_eq!(of("2.50"), SqlType::Numeric);
        assert_eq!(of("0.1234567890123456789"), SqlType::Text);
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

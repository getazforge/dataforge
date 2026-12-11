//! Proposes a column type for a new table from the values a file holds.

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
    pub fn name(self) -> &'static str {
        match self {
            Self::Integer => "integer",
            Self::Bigint => "bigint",
            Self::Numeric => "numeric",
            Self::Boolean => "boolean",
            Self::Date => "date",
            Self::Text => "text",
        }
    }

    /// The narrowest type every non-NULL value fits; `text` when none is given.
    pub fn of<'a>(values: impl IntoIterator<Item = &'a str>) -> Self {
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
            candidates.retain(|t| t.accepts(value));
        }
        match (seen, candidates.first()) {
            (true, Some(narrowest)) => *narrowest,
            _ => Self::Text,
        }
    }

    fn accepts(self, value: &str) -> bool {
        match self {
            Self::Integer => value.parse::<i32>().is_ok(),
            Self::Bigint => value.parse::<i64>().is_ok(),
            Self::Numeric => is_decimal(value),
            Self::Boolean => ["true", "false", "t", "f"]
                .iter()
                .any(|b| value.eq_ignore_ascii_case(b)),
            Self::Date => is_date(value),
            Self::Text => true,
        }
    }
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

    #[test]
    fn picks_the_narrowest_type() {
        assert_eq!(SqlType::of(["1", "2", "-3"]), SqlType::Integer);
        assert_eq!(SqlType::of(["1", "9999999999"]), SqlType::Bigint);
        assert_eq!(SqlType::of(["1", "2.50"]), SqlType::Numeric);
        assert_eq!(SqlType::of(["true", "F"]), SqlType::Boolean);
        assert_eq!(SqlType::of(["2025-01-05", "2025-02-10"]), SqlType::Date);
        assert_eq!(SqlType::of(["2025-13-01"]), SqlType::Text);
        assert_eq!(SqlType::of(["Ana", "1"]), SqlType::Text);
        assert_eq!(SqlType::of([]), SqlType::Text);
    }
}

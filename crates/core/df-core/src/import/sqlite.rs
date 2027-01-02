//! What SQLite changes in silence: a number with more digits than it holds, which it
//! stores as the nearest float in a column that takes numbers.

use df_driver_api::{ExecOutcome, Param, Session};

use crate::CoreError;
use crate::affinity::Affinity;
use crate::import::exact::fraction_digits;

/// SQLite compares names without case.
const STRICT: &str = "\
select strict from pragma_table_list
where schema = ?1 collate nocase and name = ?2 collate nocase";

pub(super) async fn is_strict(
    session: &mut dyn Session,
    (schema, table): (&str, &str),
) -> Result<bool, CoreError> {
    let params = [schema, table].map(|name| Some(Param::Text(name.to_owned())));
    let answer = session.execute_with_params(STRICT, &params, 1).await?;
    let ExecOutcome::Rows(set) = answer else {
        let what = format!("the table {table}");
        return Err(CoreError::UnexpectedResult(what));
    };
    let strict = set.rows.first().and_then(|row| row.first()?.as_deref());
    Ok(strict == Some("1"))
}

/// Whether a column of `affinity` stores `text` with all its digits. What is not a number
/// it keeps as text.
pub(super) fn keeps(affinity: Affinity, text: &str) -> bool {
    // The spaces SQLite allows around a number.
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
    let whole = match affinity {
        Affinity::Integer | Affinity::Numeric => text.parse::<i64>().is_ok(),
        // It makes a float of an integer too.
        Affinity::Real => false,
        Affinity::Text | Affinity::Blob => return true,
    };
    // `inf` and `nan` are text to SQLite, numbers to Rust.
    let numeric = text.bytes().all(|b| b"0123456789+-.eE".contains(&b));
    match text.parse::<f64>() {
        Ok(float) if numeric && !whole => {
            // The shortest text that reads back as the float.
            float.is_finite() && digits(text) == digits(&format!("{float:e}"))
        }
        _ => true,
    }
}

/// The significant digits of a number and the place of the last one.
fn digits(number: &str) -> (String, i64) {
    let mantissa = number.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits.trim_matches('0').to_owned(), fraction_digits(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(affinity: Affinity, kept: bool, values: &[&str]) {
        for value in values {
            assert_eq!(keeps(affinity, value), kept, "{affinity:?} {value}");
        }
    }

    #[test]
    fn keeps_the_numbers_whose_digits_come_back() {
        for affinity in [Affinity::Integer, Affinity::Numeric, Affinity::Real] {
            let kept = [
                "1.5",
                "42",
                "-0.0",
                "0.1",
                "+.50",
                "7.",
                " 12.50 ",
                "15e-1",
                "100e-2",
                "1e20",
                "100000000000000000000",
                "0.30000000000000004",
            ];
            check(affinity, true, &kept);
            let changed = [
                "12345678901234567890.5",
                "0.1234567890123456789",
                "-18446744073709551616",
                "12345678901234567.0",
                "1e400",
                "1e-400",
            ];
            check(affinity, false, &changed);
        }
    }

    #[test]
    fn keeps_an_integer_of_64_bits_unless_the_column_is_real() {
        let integers = ["9223372036854775807", "-9007199254740993"];
        check(Affinity::Integer, true, &integers);
        check(Affinity::Numeric, true, &integers);
        check(Affinity::Real, false, &integers);
    }

    #[test]
    fn keeps_what_sqlite_stores_as_text() {
        let texts = ["abc", "", "inf", "NaN", "0x10", "1.2.3", "1e", "\u{a0}1.5"];
        check(Affinity::Numeric, true, &texts);
        check(Affinity::Real, true, &texts);
        for affinity in [Affinity::Text, Affinity::Blob] {
            check(affinity, true, &["0.1234567890123456789"]);
        }
    }
}

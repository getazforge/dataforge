//! Dates: milliseconds in BSON, text in a statement and in a cell.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// RFC 3339 in UTC, or the milliseconds for a year that has no such form.
pub(super) fn text(millis: i64) -> String {
    let date = Timestamp::from_millisecond(millis)
        .ok()
        .filter(|date| (0..=9999).contains(&TimeZone::UTC.to_datetime(*date).year()));
    match date {
        Some(date) if millis % 1000 == 0 => date.to_string(),
        Some(date) => format!("{date:.3}"),
        None => millis.to_string(),
    }
}

/// Reads what [`text`] writes, and a date or a date and time without a zone, which are UTC.
pub(super) fn millis(text: &str) -> Option<i64> {
    if let Ok(millis) = text.parse() {
        return Some(millis);
    }
    let date = text.parse::<Timestamp>().or_else(|_| {
        let civil = text.parse::<DateTime>()?;
        TimeZone::UTC.to_timestamp(civil)
    });
    Some(date.ok()?.as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_read_back_as_it_was() {
        for (ms, shown) in [
            (0, "1970-01-01T00:00:00Z"),
            (1_714_979_289_120, "2024-05-06T07:08:09.120Z"),
            (-1, "1969-12-31T23:59:59.999Z"),
            (-62_167_219_200_000, "0000-01-01T00:00:00Z"),
            (-62_167_219_200_001, "-62167219200001"),
            (253_402_300_800_000, "253402300800000"),
            (i64::MAX, "9223372036854775807"),
            (i64::MIN, "-9223372036854775808"),
        ] {
            assert_eq!(text(ms), shown);
            assert_eq!(millis(shown), Some(ms), "{shown}");
        }
    }

    #[test]
    fn a_date_without_a_zone_is_utc() {
        let noon = Some(1_714_996_800_000);
        for text in [
            "2024-05-06T12:00:00Z",
            "2024-05-06T14:00:00+02:00",
            "2024-05-06T12:00:00",
            "2024-05-06 12:00",
        ] {
            assert_eq!(millis(text), noon, "{text}");
        }
        assert_eq!(millis("2024-05-06"), Some(1_714_953_600_000));
        for text in ["", "2024-13-01", "2024-05-06T25:00:00Z", "yesterday"] {
            assert_eq!(millis(text), None, "{text}");
        }
    }
}

//! Dates and times, from the day and tick counts TDS carries.

use jiff::ToSpan;
use jiff::civil::{Date as CivilDate, DateTime as CivilDateTime, Time as CivilTime};
use tiberius::time::{Date, DateTime, DateTime2, DateTimeOffset, SmallDateTime, Time};

/// `days` after the first of January of `year`.
fn day(year: i16, days: i64) -> CivilDate {
    // Every count the server sends is within `jiff`'s years (up to 9999).
    let base = jiff::civil::date(year, 1, 1);
    base.saturating_add(days.days())
}

pub(super) fn date(value: Date) -> String {
    day(1, i64::from(value.days())).to_string()
}

/// `hh:mm:ss` and as many fraction digits as the column's `scale`.
pub(super) fn time(value: Time) -> String {
    let scale = usize::from(value.scale());
    let per_second = 10_u64.pow(u32::from(value.scale()));
    let seconds = value.increments() / per_second;
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if scale > 0 {
        let fraction = value.increments() % per_second;
        text.push_str(&format!(".{fraction:0scale$}"));
    }
    text
}

/// `datetime` counts in 1/300 of a second and prints milliseconds.
pub(super) fn datetime(value: DateTime) -> String {
    let millis = (u64::from(value.seconds_fragments()) * 1000 + 150) / 300;
    let date = day(1900, i64::from(value.days()));
    format!("{date} {}", time(Time::new(millis, 3)))
}

/// `smalldatetime` counts minutes.
pub(super) fn small_datetime(value: SmallDateTime) -> String {
    let seconds = u64::from(value.seconds_fragments()) * 60;
    let date = day(1900, i64::from(value.days()));
    format!("{date} {}", time(Time::new(seconds, 0)))
}

pub(super) fn datetime2(value: DateTime2) -> String {
    format!("{} {}", date(value.date()), time(value.time()))
}

/// The wire carries UTC and the offset in minutes; the server prints local time.
pub(super) fn datetime_offset(value: DateTimeOffset) -> String {
    let utc = value.datetime2();
    let scale = utc.time().scale();
    let per_second = 10_u64.pow(u32::from(scale));
    let increments = utc.time().increments();
    let seconds = i64::try_from(increments / per_second).unwrap_or_default();
    let local =
        CivilDateTime::from_parts(day(1, i64::from(utc.date().days())), CivilTime::midnight())
            .saturating_add(seconds.seconds())
            .saturating_add(i64::from(value.offset()).minutes());
    let clock = local.time();
    let whole = u64::from(clock.hour().unsigned_abs()) * 3600
        + u64::from(clock.minute().unsigned_abs()) * 60
        + u64::from(clock.second().unsigned_abs());
    let local_time = Time::new(whole * per_second + increments % per_second, scale);
    let offset = value.offset();
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.unsigned_abs();
    format!(
        "{} {} {sign}{:02}:{:02}",
        local.date(),
        time(local_time),
        offset / 60,
        offset % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days from 0001-01-01 to 2025-01-02.
    const DAY: u32 = 739_252;

    #[test]
    fn prints_dates_and_times_with_the_columns_scale() {
        assert_eq!(date(Date::new(0)), "0001-01-01");
        assert_eq!(date(Date::new(DAY)), "2025-01-02");
        assert_eq!(time(Time::new(110_450, 0)), "30:40:50");
        assert_eq!(time(Time::new(1_104_500_600, 7)), "00:01:50.4500600");
        let value = DateTime2::new(Date::new(DAY), Time::new(11_045_060, 3));
        assert_eq!(datetime2(value), "2025-01-02 03:04:05.060");
    }

    #[test]
    fn prints_the_legacy_types_as_the_server_does() {
        assert_eq!(datetime(DateTime::new(0, 2)), "1900-01-01 00:00:00.007");
        assert_eq!(
            datetime(DateTime::new(-1, 25_919_999)),
            "1899-12-31 23:59:59.997"
        );
        assert_eq!(
            small_datetime(SmallDateTime::new(1, 61)),
            "1900-01-02 01:01:00"
        );
    }

    #[test]
    fn prints_an_offset_value_in_its_own_time() {
        // 23:30 UTC the day before, at +02:00.
        let utc = DateTime2::new(Date::new(DAY - 1), Time::new(846_005, 1));
        assert_eq!(
            datetime_offset(DateTimeOffset::new(utc, 120)),
            "2025-01-02 01:30:00.5 +02:00"
        );
        assert_eq!(
            datetime_offset(DateTimeOffset::new(utc, -330)),
            "2025-01-01 18:00:00.5 -05:30"
        );
    }
}

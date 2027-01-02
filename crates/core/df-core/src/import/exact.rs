//! The values a server would change to make them fit their column, without saying so: an
//! import refuses them before they are sent. What each engine changes is in its module.

use std::borrow::Cow;

use df_driver_api::{ColumnInfo, Engine, Session};

use super::insert::Written;
use super::mapping::column_named;
use super::reader::Record;
use super::{ProposedColumn, Rejection, mssql, mysql, postgres, sqlite};
use crate::CoreError;
use crate::affinity::Affinity;

/// What a column takes, as far as its server would change a value to make it fit.
#[derive(Clone, Copy, Debug)]
enum Takes {
    Postgres(postgres::Takes),
    MySql(mysql::Takes),
    SqlServer(mssql::Takes),
    Sqlite(Affinity),
}

#[derive(Clone, Debug)]
struct Column {
    name: String,
    type_name: String,
    takes: Takes,
}

impl Column {
    fn new(engine: Engine, name: &str, type_name: &str) -> Self {
        Self {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
            takes: match engine {
                Engine::Postgres => Takes::Postgres(postgres::Takes::of(type_name)),
                Engine::SqlServer => Takes::SqlServer(mssql::Takes::of(type_name)),
                Engine::Sqlite => Takes::Sqlite(Affinity::of(type_name)),
                _ => Takes::MySql(mysql::Takes::of(engine, type_name)),
            },
        }
    }

    /// `text` as it is sent, borrowed when it is unchanged; `None` when the column would
    /// keep another value.
    fn fit<'a>(&self, text: &'a str) -> Option<Cow<'a, str>> {
        match self.takes {
            Takes::Postgres(takes) => takes.keeps(text).then_some(Cow::Borrowed(text)),
            Takes::MySql(takes) => takes.fit(&self.type_name, text),
            Takes::SqlServer(takes) => takes.keeps(text).then_some(Cow::Borrowed(text)),
            Takes::Sqlite(affinity) => sqlite::keeps(affinity, text).then_some(Cow::Borrowed(text)),
        }
    }

    fn written(&self) -> Written {
        match self.takes {
            Takes::Postgres(_) | Takes::SqlServer(_) | Takes::Sqlite(_) => Written::Literal,
            Takes::MySql(takes) => takes.written(),
        }
    }
}

/// The column each value of a record goes into, in the record's order; `None` for a name
/// the table does not have, which the insert refuses.
#[derive(Debug, Default)]
pub(super) struct Columns(Vec<Option<Column>>);

impl Columns {
    pub fn proposed(engine: Engine, columns: &[ProposedColumn]) -> Self {
        let column = |c: &ProposedColumn| Column::new(engine, &c.name, c.sql_type.name(engine));
        Self(columns.iter().map(|c| Some(column(c))).collect())
    }

    /// Those of columns already read: the name and type of each.
    pub fn typed<'a>(
        engine: Engine,
        columns: impl Iterator<Item = Option<(&'a str, &'a str)>>,
    ) -> Self {
        let column = |(name, type_name)| Column::new(engine, name, type_name);
        Self(columns.map(|c| c.map(column)).collect())
    }

    /// Those `names` asks for of the table `schema.table`, or all without names.
    pub async fn read(
        session: &mut dyn Session,
        engine: Engine,
        (schema, table): (&str, &str),
        names: Option<&[String]>,
    ) -> Result<Self, CoreError> {
        let columns = session.describe_table(schema, table).await?.columns;
        let found: Vec<_> = match names {
            Some(names) => names.iter().map(|n| column_named(&columns, n)).collect(),
            None => columns.iter().map(Some).collect(),
        };
        let column = |c: &ColumnInfo| Column::new(engine, &c.name, &c.type_name);
        let mut columns: Vec<_> = found.into_iter().map(|c| c.map(column)).collect();
        if engine == Engine::Postgres {
            let mut types = postgres::Types::default();
            for column in columns.iter_mut().flatten() {
                let takes = types.takes(session, &column.type_name).await?;
                column.takes = Takes::Postgres(takes);
            }
        }
        if engine == Engine::Sqlite && sqlite::is_strict(session, (schema, table)).await? {
            // There `any` keeps a text as text, not as the number it would be elsewhere.
            for column in columns.iter_mut().flatten() {
                if column.type_name.eq_ignore_ascii_case("any") {
                    column.takes = Takes::Sqlite(Affinity::Blob);
                }
            }
        }
        Ok(Self(columns))
    }

    pub fn written(&self) -> Vec<Written> {
        let written = |c: &Option<Column>| c.as_ref().map(Column::written).unwrap_or_default();
        self.0.iter().map(written).collect()
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        let named = |c: &Option<Column>| c.as_ref().is_some_and(|c| c.name == name);
        self.0.iter().position(named)
    }

    /// `record` as it is sent, or its first value that its column would change.
    pub fn fit(&self, mut record: Record) -> Result<Record, Box<Rejection>> {
        for (ix, column) in self.0.iter().enumerate() {
            let (Some(column), Some(Some(text))) = (column, record.fields.get(ix)) else {
                continue;
            };
            let sent = match column.fit(text) {
                Some(Cow::Borrowed(_)) => continue,
                Some(Cow::Owned(sent)) => sent,
                None => {
                    let refused = Rejection::of_value(&record, ix, &column.name, &column.type_name);
                    return Err(Box::new(refused));
                }
            };
            record.fields[ix] = Some(sent);
        }
        Ok(record)
    }
}

/// The last number a type declares in parentheses: a scale, a precision or a length.
pub(super) fn declared(type_name: &str) -> Option<i64> {
    let (_, rest) = type_name.split_once('(')?;
    let (numbers, _) = rest.split_once(')')?;
    numbers.rsplit(',').next()?.trim().parse().ok()
}

/// How many digits after the point a column needs to hold `text`, a number or a time of
/// day. Fewer than none when the number ends in zeros before the point.
pub(super) fn fraction_digits(text: &str) -> i64 {
    let (number, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    // An offset may follow the fraction of a time.
    let end = fraction.find(|c: char| !c.is_ascii_digit());
    let fraction = fraction[..end.unwrap_or(fraction.len())].trim_end_matches('0');
    let length = |digits: &str| i64::try_from(digits.len()).unwrap_or(i64::MAX);
    let digits = if fraction.is_empty() {
        let whole = whole.trim();
        let significant = whole.trim_end_matches('0');
        if significant.trim_start_matches(['-', '+']).is_empty() {
            return i64::MIN; // Zero fits whatever its exponent.
        }
        length(significant) - length(whole)
    } else {
        length(fraction)
    };
    digits.saturating_sub(exponent.trim().parse().unwrap_or(0))
}

/// The time of day in `text`, and what follows it. A date has many forms, some with
/// spaces, points or a year at the end, so the time is told by its colon. Without one it
/// is the digits after a whole date, or a time alone with a fraction: `030405.7`.
pub(super) fn clock(text: &str) -> Option<&str> {
    let text = text.trim();
    let is_digit = |c: char| c.is_ascii_digit();
    if let Some(colon) = text.find(':') {
        let hour = text[..colon].trim_end_matches(is_digit).len();
        return Some(&text[hour..]);
    }
    if text.find('.') == Some(6) && text[..6].chars().all(is_digit) {
        return Some(text);
    }
    let (date, time) = text.split_once([' ', 'T', 't'])?;
    let is_whole_date = date.len() >= 6 && date.starts_with(is_digit);
    (is_whole_date && time.starts_with(is_digit)).then_some(time)
}

/// Whether `time`, as `clock` finds it, is the one a date alone stands for.
pub(super) fn is_midnight(time: &str) -> bool {
    let time = time.to_ascii_lowercase();
    let time = match time.strip_suffix("am") {
        Some(morning) => morning.strip_prefix("12").unwrap_or(morning),
        None => &time,
    };
    !time.ends_with("pm") && !time.bytes().any(|b| matches!(b, b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_digits_a_value_needs() {
        let cases = [
            ("1.500", 1),
            ("-.005", 3),
            ("7.", 0),
            ("15e-3", 3),
            ("1.5E+2", -1),
            ("100e-2", 0),
            ("1200", -2),
            ("0.000", i64::MIN),
            ("-0e-9", i64::MIN),
            ("03:04:05.120+02:30", 2),
            ("NaN", 0),
        ];
        for (text, digits) in cases {
            assert_eq!(fraction_digits(text), digits, "{text}");
        }
    }

    #[test]
    fn reads_the_last_number_a_type_declares() {
        assert_eq!(declared("numeric(5,-2)"), Some(-2));
        assert_eq!(declared("timestamp(3) with time zone"), Some(3));
        assert_eq!(declared("timestamp with time zone"), None);
        assert_eq!(declared("enum('a','2')"), None);
    }
}

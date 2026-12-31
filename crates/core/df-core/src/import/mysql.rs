//! What MySQL and MariaDB need that the others do not: even in strict mode they round a
//! number or a time to fit its column, and take the text of a number for the position of
//! an `enum`'s label. Such values are refused before they are sent, and the others
//! written as each column takes them. A server error names its row and column in words.

use std::fmt::Write as _;

use df_driver_api::{ColumnInfo, DriverError, Engine, ErrorKind, ExecOutcome, Session};

use super::infer::boolean;
use super::insert::Written;
use super::mapping::column_named;
use super::reader::Record;
use super::rows::Cell;
use super::{ProposedColumn, Rejection};
use crate::CoreError;
use crate::grid::bytes::from_shown;
use crate::grid::quoting::literal;
use crate::transfer::Class;

/// The table is not there: a drop that was cancelled had already done it.
const UNKNOWN_TABLE: &str = "1051";
/// How often a drop that a cancel stopped is sent again.
const DROP_ATTEMPTS: usize = 20;

/// What a column takes, as far as the server would change a value to make it fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    /// `tinyint(1)`, which is what `boolean` is.
    Bool,
    Whole,
    /// Numbers or times of at most this many fraction digits.
    Fraction(i64),
    Date,
    /// One label of an `enum`, or several of a `set`.
    Label,
    Bits,
    Bytes,
    Any,
}

impl Takes {
    fn of(engine: Engine, type_name: &str) -> Self {
        if type_name == "tinyint(1)" || type_name == "boolean" {
            return Self::Bool;
        }
        if type_name.starts_with("enum(") || type_name.starts_with("set(") {
            return Self::Label;
        }
        match Class::of(engine, type_name) {
            Class::SmallInt | Class::Int | Class::BigInt | Class::UnsignedBig => Self::Whole,
            Class::Decimal(size) => Self::Fraction(size.map_or(0, |(_, scale)| i64::from(scale))),
            Class::Time | Class::DateTime | Class::Instant => {
                let digits = type_name.split_once('(').and_then(|(_, rest)| {
                    let digits = rest.split_once(')')?.0;
                    digits.parse().ok()
                });
                Self::Fraction(digits.unwrap_or(0))
            }
            Class::Date => Self::Date,
            Class::Bits => Self::Bits,
            Class::Binary => Self::Bytes,
            _ => Self::Any,
        }
    }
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
            takes: Takes::of(engine, type_name),
        }
    }

    /// `text` as it is sent; `None` when the column would keep another value.
    fn fit(&self, text: String) -> Option<String> {
        let truth = |text: &str| boolean(text).map(|truth| u8::from(truth).to_string());
        match self.takes {
            Takes::Bool => truth(&text).or_else(|| is_whole(&text).then_some(text)),
            Takes::Whole => is_whole(&text).then_some(text),
            Takes::Fraction(digits) => (fraction_digits(&text) <= digits).then_some(text),
            Takes::Date => (!has_time(&text)).then_some(text),
            Takes::Label => {
                let position = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
                let is_label = || self.type_name.contains(&format!("'{text}'"));
                (!position || is_label()).then_some(text)
            }
            Takes::Bits => truth(&text).or_else(|| bits(text)),
            Takes::Bytes => {
                let bytes = from_shown(&text).unwrap_or_else(|| text.into_bytes());
                Some(hex(&bytes))
            }
            Takes::Any => Some(text),
        }
    }

    fn written(&self) -> Written {
        match self.takes {
            Takes::Bits => Written::Number,
            Takes::Bytes => Written::Bytes,
            _ => Written::Literal,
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
        Ok(Self(found.into_iter().map(|c| c.map(column)).collect()))
    }

    pub fn written(&self) -> Vec<Written> {
        let written = |c: &Option<Column>| c.as_ref().map(Column::written).unwrap_or_default();
        self.0.iter().map(written).collect()
    }

    /// `record` as it is sent, or its first value that its column would change.
    pub fn fit(&self, mut record: Record) -> Result<Record, Box<Rejection>> {
        for ix in 0..record.fields.len() {
            let Some(column) = self.0.get(ix).and_then(Option::as_ref) else {
                continue;
            };
            let Some(text) = record.fields[ix].take() else {
                continue;
            };
            let Some(sent) = column.fit(text.clone()) else {
                record.fields[ix] = Some(text);
                let refused = Rejection::of_value(&record, ix, &column.name, &column.type_name);
                return Err(Box::new(refused));
            };
            record.fields[ix] = Some(sent);
        }
        Ok(record)
    }

    /// The value `error` is about. It names its column, and its row in the statement but
    /// for a NULL that is not allowed.
    pub fn blamed(&self, error: &DriverError) -> Option<Cell> {
        let null = error.message.strip_prefix("Column '");
        let (row, name) = match null.and_then(|m| m.strip_suffix("' cannot be null")) {
            Some(name) => (None, name),
            None => {
                let (rest, row) = error.message.rsplit_once(" at row ")?;
                let row = row.parse::<usize>().ok()?.checked_sub(1)?;
                let (_, column) = rest.rsplit_once(" for column ").unwrap_or_default();
                // MariaDB qualifies it: `db`.`table`.`column`.
                let name = column.rsplit_once(".`").map_or(column, |(_, name)| name);
                (Some(row), name.trim_matches(['\'', '`']))
            }
        };
        let named = |c: &Option<Column>| c.as_ref().is_some_and(|c| c.name == name);
        Some(Cell {
            row,
            column: self.0.iter().position(named),
        })
    }
}

/// Digits and a sign. Any other number would be rounded to one.
fn is_whole(text: &str) -> bool {
    let text = text.trim();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// How many digits after the point a column needs to hold `text`, a number or a time.
fn fraction_digits(text: &str) -> i64 {
    let (number, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let (_, fraction) = number.split_once('.').unwrap_or_default();
    // An offset may follow the fraction of a time.
    let end = fraction.find(|c: char| !c.is_ascii_digit());
    let digits = fraction[..end.unwrap_or(fraction.len())].trim_end_matches('0');
    let digits = i64::try_from(digits.len()).unwrap_or(i64::MAX);
    digits.saturating_sub(exponent.trim().parse().unwrap_or(0))
}

/// Whether a time other than midnight follows the date.
fn has_time(text: &str) -> bool {
    let time = text.trim().split_once([' ', 'T']);
    time.is_some_and(|(_, time)| time.bytes().any(|b| matches!(b, b'1'..=b'9')))
}

/// The number in the bits of `text`: written so already, or as the bytes an export shows.
fn bits(text: String) -> Option<String> {
    let Some(bytes) = from_shown(&text) else {
        let is_number = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        return is_number.then_some(text);
    };
    // A `bit` column holds eight bytes at most.
    let fits = !bytes.is_empty() && bytes.len() <= 8;
    let number = |bytes: Vec<u8>| bytes.iter().fold(0_u64, |n, &b| n << 8 | u64::from(b));
    fits.then(|| number(bytes).to_string())
}

fn hex(bytes: &[u8]) -> String {
    let mut digits = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a `String` does not fail.
        let _ = write!(digits, "{byte:02x}");
    }
    digits
}

/// Whether what is inserted into the table can be taken back: MyISAM and others keep it.
pub(super) async fn has_transactions(
    session: &mut dyn Session,
    engine: Engine,
    (schema, table): (&str, &str),
) -> Result<bool, CoreError> {
    let sql = format!(
        "select e.transactions from information_schema.tables t \
         join information_schema.engines e on e.engine = t.engine \
         where t.table_schema = {} and t.table_name = {}",
        literal(engine, schema),
        literal(engine, table)
    );
    let answer = session.execute(&sql, 1).await?;
    let ExecOutcome::Rows(set) = answer else {
        return Err(CoreError::UnexpectedResult("the table's engine".to_owned()));
    };
    let value = set.rows.first().and_then(|row| row.first()?.as_deref());
    Ok(value != Some("NO"))
}

/// Drops the table `name`, quoted, which this import created. What cancels an import goes
/// on until it ends and may stop this too, so it is sent again.
pub(super) async fn drop_created(session: &mut dyn Session, name: &str) -> Result<(), DriverError> {
    let sql = format!("drop table {name}");
    let mut dropped = session.execute(&sql, 0).await;
    for _ in 1..DROP_ATTEMPTS {
        match &dropped {
            Err(err) if err.kind == ErrorKind::Cancelled => {
                dropped = session.execute(&sql, 0).await;
            }
            _ => break,
        }
    }
    match dropped {
        Err(err) if err.code.as_deref() != Some(UNKNOWN_TABLE) => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(type_name: &str, text: &str) -> Option<String> {
        Column::new(Engine::MySql, "c", type_name).fit(text.to_owned())
    }

    #[test]
    fn a_value_the_server_would_change_is_refused() {
        let kept = [
            ("int", "-7"),
            ("bigint unsigned", "18446744073709551615"),
            ("decimal(5,2)", "1.500"),
            ("decimal(5,2)", "1.5e2"),
            ("datetime(3)", "2025-01-02 03:04:05.120"),
            ("timestamp", "2025-01-02 03:04:05.000+02:00"),
            ("time(6)", "03:04:05.123456"),
            ("date", "2025-01-02 00:00:00"),
            ("enum('a','2')", "2"),
            ("enum('a','2')", "a"),
            ("double", "0.1"),
            ("varchar(3)", "1.5"),
        ];
        for (type_name, text) in kept {
            assert_eq!(fit(type_name, text).as_deref(), Some(text), "{type_name}");
        }
        let changed = [
            ("int", "1.5"),
            ("tinyint(1)", "yes"),
            ("decimal(5,2)", "1.005"),
            ("decimal(5,2)", "15e-3"),
            ("datetime", "2025-01-02 03:04:05.7"),
            ("time(1)", "03:04:05.12"),
            ("date", "2025-01-02 10:00"),
            ("enum('a','b')", "1"),
            ("set('a','b')", "3"),
            ("bit(1)", "x"),
        ];
        for (type_name, text) in changed {
            assert_eq!(fit(type_name, text), None, "{type_name} {text}");
        }
    }

    #[test]
    fn booleans_bits_and_bytes_are_written_as_the_server_takes_them() {
        let sent = |type_name, text| fit(type_name, text).expect("it is taken");
        assert_eq!(sent("tinyint(1)", "True"), "1");
        assert_eq!(sent("bit(1)", "f"), "0");
        assert_eq!(sent("bit(16)", "0x0102"), "258");
        assert_eq!(sent("blob", "0x00FF"), "00ff");
        // Text that could be taken for digits is its own bytes.
        assert_eq!(sent("varbinary(9)", "beef"), "62656566");
    }

    #[test]
    fn an_error_names_its_row_and_column() {
        let column = |name| Some(Column::new(Engine::MySql, name, "int"));
        let columns = Columns(vec![column("id"), None, column("n")]);
        let blamed = |message: &str| {
            let cell = columns.blamed(&DriverError::new(ErrorKind::Server, message));
            cell.map(|cell| (cell.row, cell.column))
        };
        let cases = [
            (
                "Data too long for column 'n' at row 3",
                Some((Some(2), Some(2))),
            ),
            (
                "Incorrect integer value: 'x for column 'id' at row 9' for column `s`.`t`.`n` at row 1",
                Some((Some(0), Some(2))),
            ),
            ("Column 'id' cannot be null", Some((None, Some(0)))),
            (
                "Column count doesn't match value count at row 2",
                Some((Some(1), None)),
            ),
            ("Duplicate entry '1' for key 't.PRIMARY'", None),
        ];
        for (message, cell) in cases {
            assert_eq!(blamed(message), cell, "{message}");
        }
    }
}

//! What PostgreSQL changes in silence: it rounds a number or a time to the digits of its
//! column, drops the time a `date` is given, and the spaces past the end of a `varchar`.
//! It refuses by itself a fraction for an integer, and any other text that is too long.
//! A domain changes what its base type changes.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use df_driver_api::{Engine, ExecOutcome, Param, Session, TypeDefinition, TypeKind};

use super::exact::{declared, fraction_digits};
use crate::CoreError;
use crate::transfer::Class;

/// The schema and name of the domain that `format_type` writes as `$1`. Comparing what it
/// writes, unlike a cast to `regtype`, needs no privilege on the domain's schema.
const NAMED_DOMAIN: &str = "select n.nspname::text, t.typname::text from pg_catalog.pg_type t \
     join pg_catalog.pg_namespace n on n.oid = t.typnamespace \
     where t.typtype = 'd' and pg_catalog.format_type(t.oid, null) = $1";

/// The fraction digits of a time whose type declares none.
const TIME_DIGITS: i64 = 6;

#[derive(Clone, Copy, Debug)]
pub(super) enum Takes {
    /// Numbers of at most this many fraction digits; fewer than none rounds to hundreds.
    Fraction(i64),
    /// Times of at most this many fraction digits.
    Time(i64),
    Date,
    /// Text of at most this many characters.
    Chars(usize),
    Any,
}

impl Takes {
    pub fn of(type_name: &str) -> Self {
        let size = declared(type_name);
        // No other engine has a time of day with a zone, so it has no class.
        let zoned = type_name.starts_with("time") && type_name.ends_with(" with time zone");
        match (Class::of(Engine::Postgres, type_name), size) {
            (Class::Decimal(_), Some(scale)) => Self::Fraction(scale),
            (class, _) if zoned || matches!(class, Class::Time | Class::DateTime) => {
                Self::Time(size.unwrap_or(TIME_DIGITS))
            }
            (Class::Date, _) => Self::Date,
            // The spaces that end a `character` are padding, not part of its value.
            (Class::Chars(length), _) if type_name.starts_with("character varying") => {
                Self::Chars(length as usize)
            }
            _ => Self::Any,
        }
    }

    /// Whether the server stores `text` as it is, or refuses it by itself.
    pub fn keeps(self, text: &str) -> bool {
        match self {
            Self::Fraction(digits) if text.contains('_') => {
                fraction_digits(&text.replace('_', "")) <= digits
            }
            Self::Fraction(digits) => fraction_digits(text) <= digits,
            Self::Time(digits) => clock(text).is_none_or(|time| fraction_digits(time) <= digits),
            Self::Date => clock(text).is_none_or(is_midnight),
            Self::Chars(length) => {
                let fits = |text: &str| text.chars().nth(length).is_none();
                fits(text) || !fits(text.trim_end_matches(' '))
            }
            Self::Any => true,
        }
    }
}

/// The types of each schema a domain was found in.
#[derive(Default)]
pub(super) struct Types(HashMap<String, Vec<TypeDefinition>>);

impl Types {
    /// What a column of `type_name` takes: for a domain, what the last base under it does.
    pub async fn takes(
        &mut self,
        session: &mut dyn Session,
        type_name: &str,
    ) -> Result<Takes, CoreError> {
        let mut stored = type_name.to_owned();
        while let Some(base) = self.base(session, &stored).await? {
            stored = base;
        }
        Ok(Takes::of(&stored))
    }

    /// The type the domain `type_name` is over; `None` when it is not a domain.
    async fn base(
        &mut self,
        session: &mut dyn Session,
        type_name: &str,
    ) -> Result<Option<String>, CoreError> {
        let param = [Some(Param::Text(type_name.to_owned()))];
        let answer = session.execute_with_params(NAMED_DOMAIN, &param, 1).await?;
        let ExecOutcome::Rows(set) = answer else {
            let what = format!("the type {type_name}");
            return Err(CoreError::UnexpectedResult(what));
        };
        let Some([Some(schema), Some(name)]) = set.rows.first().map(Vec::as_slice) else {
            return Ok(None);
        };
        let types = match self.0.entry(schema.clone()) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(unread) => {
                let types = session.type_definitions(schema).await?;
                unread.insert(types)
            }
        };
        let found = types.iter().find(|t| &t.name == name);
        Ok(found.and_then(|t| match &t.kind {
            TypeKind::Domain { base_type, .. } => Some(base_type.clone()),
            _ => None,
        }))
    }
}

/// The time of day in `text`, and what follows it. A date has many forms, some with
/// spaces, points or a year at the end, so the time is told by its colon. Without one it
/// is the digits after a whole date, or a time alone with a fraction: `030405.7`.
fn clock(text: &str) -> Option<&str> {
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

fn is_midnight(time: &str) -> bool {
    let time = time.to_ascii_lowercase();
    let time = match time.strip_suffix("am") {
        Some(morning) => morning.strip_prefix("12").unwrap_or(morning),
        None => &time,
    };
    !time.ends_with("pm") && !time.bytes().any(|b| matches!(b, b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use df_driver_api::{Column, RowSet};

    use super::*;
    use crate::test_session::Scripted;

    #[tokio::test]
    async fn a_domain_takes_what_its_last_base_does() {
        let domain = |name: &str, base_type: &str| TypeDefinition {
            name: name.to_owned(),
            kind: TypeKind::Domain {
                base_type: base_type.to_owned(),
                collation: None,
                default: None,
                not_null: false,
                checks: Vec::new(),
            },
            depends_on: Vec::new(),
        };
        let found = |names: &[&str]| RowSet {
            columns: Vec::<Column>::new(),
            rows: names
                .iter()
                .map(|name| vec![Some("a".to_owned()), Some((*name).to_owned())])
                .collect(),
            has_more: false,
        };
        let mut session = Scripted {
            types: vec![domain("cost", "price"), domain("price", "numeric(5,2)")],
            // The base under them is no domain, so none is found.
            answers: [found(&["cost"]), found(&["price"]), found(&[])].into(),
            ..Scripted::default()
        };
        let takes = Types::default().takes(&mut session, "cost").await;
        assert!(!takes.unwrap().keeps("1.005"));
        assert!(session.answers.is_empty());
    }

    #[test]
    fn a_value_the_server_would_change_is_told() {
        let kept = [
            ("numeric(5,2)", "1.500"),
            ("numeric(5,2)", " 1.5e2 "),
            ("numeric(5,2)", "0e-9"),
            ("numeric(5,2)", "NaN"),
            ("numeric(5,-2)", "1200"),
            ("numeric", "1.00000000005"),
            ("double precision", "0.12345678901234567890"),
            ("real", "0.123456789"),
            ("text", "2025-01-02 03:04:05.1234567"),
            ("date", "2025-01-02"),
            ("date", "2025-01-02T00:00:00Z"),
            ("date", "1/2/2025 12:00:00 AM"),
            ("date", "January 2, 2025"),
            ("date", "2 Jan 2025"),
            ("date", "15-Oct-2025"),
            ("date", "02.01.2025"),
            ("date", "infinity"),
            ("timestamp(0) without time zone", "02.01.2025 03:04:05"),
            ("timestamp(3) without time zone", "2025-01-02 03:04:05.120"),
            ("timestamp without time zone", "2025-01-02 03:04:05.1234560"),
            (
                "timestamp(3) with time zone",
                "2025-01-02 03:04:05.12+02:30",
            ),
            ("time(2) without time zone", "03:04:05.120"),
            ("character varying(3)", "ñññ"),
            ("character varying", "ab    "),
            ("character(3)", "ab    "),
            // The server refuses these by itself.
            ("character varying(3)", "abcd  "),
            ("character(3)", "abcd"),
            ("integer", "1.5"),
        ];
        for (type_name, text) in kept {
            assert!(Takes::of(type_name).keeps(text), "{type_name} {text}");
        }
        let changed = [
            ("numeric(5,2)", "1.005"),
            ("numeric(5,2)", "15e-3"),
            ("numeric(5,2)", "1.00_5"),
            ("numeric(5,0)", "1.5"),
            ("numeric(5,-2)", "1234"),
            ("date", "2025-01-02 10:00"),
            ("date", "2025-01-02T101112"),
            ("date", "20250102 1011"),
            ("date", "Jan 2 2025 10:00"),
            ("date", "1/2/2025 12:00 PM"),
            ("date", "1/2/2025 1:00 AM"),
            ("date", "2025-01-02 00:00:00.4"),
            ("timestamp(0) without time zone", "02 Dec 2025 03:04:05.7"),
            ("timestamp(0) without time zone", "20250102T030405.7"),
            ("timestamp without time zone", "2025-01-02 03:04:05.1234567"),
            ("timestamp(3) with time zone", "2025-01-02 03:04:05.1234+02"),
            ("time(0) without time zone", "030405.7"),
            ("time(1) with time zone", "03:04:05.12+02"),
            ("character varying(3)", "ab    "),
        ];
        for (type_name, text) in changed {
            assert!(!Takes::of(type_name).keeps(text), "{type_name} {text}");
        }
    }
}

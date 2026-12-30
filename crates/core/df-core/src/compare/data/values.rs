//! How a value of each class is read, so that two engines' values can be told the same.

use crate::transfer::{Class, without_utc};

/// How the values of two columns are read to be the same: a boolean on one side is one on
/// the other, even where that side stores a number.
pub(super) fn shared(left: Class, right: Class) -> Class {
    let weight = |class| match class {
        Class::Bool => 6,
        Class::Binary => 5,
        Class::Instant => 4,
        Class::Uuid => 3,
        Class::Real => 2,
        Class::Double | Class::Decimal(_) | Class::DateTime | Class::Time => 1,
        _ => 0,
    };
    if weight(right) > weight(left) {
        right
    } else {
        left
    }
}

/// The text a value is compared by, the same for every way the engines print it.
pub(super) fn canonical(class: Class, value: &str) -> String {
    match class {
        Class::Bool => match value {
            "true" | "t" => "1".to_owned(),
            "false" | "f" => "0".to_owned(),
            _ => value.to_owned(),
        },
        Class::Binary => {
            let hex = ["\\x", "0x", "X'"]
                .iter()
                .find_map(|prefix| value.strip_prefix(prefix))
                .unwrap_or(value);
            hex.trim_end_matches('\'').to_ascii_lowercase()
        }
        Class::Uuid => value.to_ascii_lowercase(),
        Class::Real => value
            .parse::<f32>()
            .map_or_else(|_| value.to_owned(), |n| n.to_string()),
        Class::Double => value
            .parse::<f64>()
            .map_or_else(|_| value.to_owned(), |n| n.to_string()),
        Class::Decimal(_) => trim_fraction(value),
        Class::Instant => trim_fraction(without_utc(value)),
        Class::DateTime | Class::Time => trim_fraction(value),
        _ => value.to_owned(),
    }
}

/// `1.50` as `1.5` and `10:00:00.000` as `10:00:00`.
fn trim_fraction(value: &str) -> String {
    match value.rsplit_once('.') {
        Some((whole, fraction)) if fraction.bytes().all(|b| b.is_ascii_digit()) => {
            match fraction.trim_end_matches('0') {
                "" => whole.to_owned(),
                fraction => format!("{whole}.{fraction}"),
            }
        }
        _ => value.to_owned(),
    }
}

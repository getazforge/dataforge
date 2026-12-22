//! Count and sum of cells already loaded in the window (GRD-011). Nothing is asked of
//! the server, and sums are exact: decimal text is added as scaled integers.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aggregate {
    /// Cells that are not NULL.
    pub count: u64,
    /// Written with the largest scale among the cells. `None` when there is nothing
    /// to add, a cell is not a decimal number, or the sum needs more than 38 digits.
    pub sum: Option<String>,
}

impl fmt::Display for Aggregate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "count = {}", self.count)?;
        match &self.sum {
            Some(sum) => write!(f, ", sum = {sum}"),
            None => Ok(()),
        }
    }
}

/// Aggregates the selected cells; `None` is NULL.
pub fn aggregate<'a>(cells: impl IntoIterator<Item = Option<&'a str>>) -> Aggregate {
    let mut count = 0;
    let mut sum = Some(Decimal::default());
    for cell in cells {
        let Some(cell) = cell else { continue };
        count += 1;
        sum = sum.and_then(|sum| sum.add(Decimal::parse(cell)?));
    }
    Aggregate {
        count,
        sum: sum.filter(|_| count > 0).map(|sum| sum.to_string()),
    }
}

/// `units / 10^scale`.
#[derive(Clone, Copy, Default)]
struct Decimal {
    units: i128,
    scale: u32,
}

impl Decimal {
    /// An optionally negative number with an optional fraction, as the server prints
    /// integers and numerics.
    ///
    /// A plain loop over the bytes: this runs for every selected cell, and a debug
    /// build does not inline iterator and `Option` adapters.
    fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let negative = bytes.first() == Some(&b'-');
        let start = usize::from(negative);
        let mut units = 0i128;
        let mut point = None;
        let mut at = start;
        while at < bytes.len() {
            match bytes[at] {
                digit @ b'0'..=b'9' => {
                    units = units.checked_mul(10)?.checked_add((digit - b'0') as i128)?;
                }
                b'.' if point.is_none() && at > start => point = Some(at),
                _ => return None,
            }
            at += 1;
        }
        let scale = match point {
            Some(point) => bytes.len() - point - 1,
            None => 0,
        };
        // No digits at all, or a point with none after it.
        if at == start || (point.is_some() && scale == 0) {
            return None;
        }
        Some(Self {
            units: if negative { -units } else { units },
            scale: u32::try_from(scale).ok()?,
        })
    }

    /// The sum keeps the largest scale seen, so most cells already match it.
    fn add(self, other: Self) -> Option<Self> {
        let scale = if other.scale > self.scale {
            other.scale
        } else {
            self.scale
        };
        Some(Self {
            units: self.units_at(scale)?.checked_add(other.units_at(scale)?)?,
            scale,
        })
    }

    /// `units` written with `scale` decimals, which is never fewer than it has.
    fn units_at(self, scale: u32) -> Option<i128> {
        if scale == self.scale {
            return Some(self.units);
        }
        self.units
            .checked_mul(10i128.checked_pow(scale - self.scale)?)
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scale = self.scale as usize;
        let sign = if self.units < 0 { "-" } else { "" };
        // At least one digit before the point.
        let digits = format!("{:0>width$}", self.units.unsigned_abs(), width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        let point = if scale == 0 { "" } else { "." };
        write!(f, "{sign}{whole}{point}{fraction}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selected cells, their count and their sum.
    type Case<'a> = (&'a [Option<&'a str>], u64, Option<&'a str>);

    #[test]
    fn counts_and_sums_the_cells_that_hold_a_value() {
        let huge = "9".repeat(39);
        // Fits as it is, but not with one more decimal.
        let wide = "9".repeat(38);
        let cases: &[Case] = &[
            (&[Some("1.5"), Some("2.25")], 2, Some("3.75")),
            (
                &[Some("100"), Some("35.60"), Some("0.40")],
                3,
                Some("136.00"),
            ),
            (&[Some("-2.50"), Some("1")], 2, Some("-1.50")),
            (&[Some("-0.05"), Some("0.01")], 2, Some("-0.04")),
            (&[Some("1.5"), Some("-1.5")], 2, Some("0.0")),
            (&[Some("7"), None, Some("3")], 2, Some("10")),
            (&[None, None], 0, None),
            (&[], 0, None),
            (&[Some("1"), Some("paid"), Some("2")], 3, None),
            (&[Some("NaN")], 1, None),
            (&[Some("1e+20")], 1, None),
            (&[Some("")], 1, None),
            (&[Some("1.")], 1, None),
            (&[Some(&huge)], 1, None),
            (&[Some("-")], 1, None),
            (&[Some(".5")], 1, None),
            (&[Some("-.5")], 1, None),
            (&[Some("1.2.3")], 1, None),
            // Scales that grow and shrink across the selection.
            (
                &[
                    Some("1"),
                    Some("0.5"),
                    Some("2"),
                    Some("0.125"),
                    Some("0.5"),
                ],
                5,
                Some("4.125"),
            ),
            // A negative cell after a wider one.
            (&[Some("10.125"), Some("-3")], 2, Some("7.125")),
            // Widening the sum, then widening a cell, overflows.
            (&[Some(&wide), Some("0.1")], 2, None),
            (&[Some("0.1"), Some(&wide)], 2, None),
        ];
        for &(cells, count, sum) in cases {
            let sum = sum.map(str::to_owned);
            assert_eq!(
                aggregate(cells.iter().copied()),
                Aggregate { count, sum },
                "{cells:?}"
            );
        }
    }

    #[test]
    fn reads_as_a_status_bar_summary() {
        assert_eq!(
            aggregate([Some("1.50"), Some("2")]).to_string(),
            "count = 2, sum = 3.50"
        );
        assert_eq!(aggregate([Some("a")]).to_string(), "count = 1");
    }
}

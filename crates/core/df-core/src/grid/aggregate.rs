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
    for cell in cells.into_iter().flatten() {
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
    fn parse(text: &str) -> Option<Self> {
        let (sign, digits) = match text.strip_prefix('-') {
            Some(digits) => (-1, digits),
            None => (1, text),
        };
        let (whole, fraction) = match digits.split_once('.') {
            Some((_, "")) => return None,
            Some(parts) => parts,
            None => (digits, ""),
        };
        if whole.is_empty() {
            return None;
        }
        let units = whole
            .bytes()
            .chain(fraction.bytes())
            .try_fold(0i128, |units, b| {
                let digit = b.is_ascii_digit().then(|| i128::from(b - b'0'))?;
                units.checked_mul(10)?.checked_add(digit)
            })?;
        Some(Self {
            units: sign * units,
            scale: u32::try_from(fraction.len()).ok()?,
        })
    }

    fn add(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);
        let widen = |d: Self| d.units.checked_mul(10i128.checked_pow(scale - d.scale)?);
        Some(Self {
            units: widen(self)?.checked_add(widen(other)?)?,
            scale,
        })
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

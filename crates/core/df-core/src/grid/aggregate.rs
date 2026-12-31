//! Numbers of the cells already loaded in the window (GRD-011). Nothing is asked of the
//! server, and no float is used: decimal text is added as scaled integers.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aggregate {
    /// Cells that are not NULL.
    pub count: u64,
    /// Written with the largest scale among the cells. `None` when there is nothing
    /// to add, a cell is not a decimal number, or the sum needs more than 38 digits.
    pub sum: Option<String>,
    /// Over the cells that are numbers, leaving the others out. `None` when there is no
    /// such cell, or one is a number that cannot be held exactly (`1e+20`, `NaN`).
    pub numbers: Option<Numbers>,
}

/// Written with the largest scale among the numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers {
    /// The cells that are numbers.
    pub count: u64,
    pub min: String,
    pub max: String,
    /// The average and the median take up to four more decimals, rounding half away from
    /// zero. `None` when that needs more than 38 digits.
    pub average: Option<String>,
    pub median: Option<String>,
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
    let mut numbers = Vec::new();
    let mut exact = true;
    for cell in cells {
        let Some(cell) = cell else { continue };
        count += 1;
        let number = Decimal::parse(cell);
        sum = sum.and_then(|sum| sum.add(number?));
        match number {
            Some(number) => numbers.push(number),
            None => exact &= !is_inexact_number(cell),
        }
    }
    Aggregate {
        count,
        sum: sum.filter(|_| count > 0).map(|sum| sum.to_string()),
        numbers: exact.then(|| describe(&numbers)).flatten(),
    }
}

/// A number the server printed that `Decimal` does not hold: leaving it out as if it
/// were text would give a wrong minimum or maximum.
fn is_inexact_number(text: &str) -> bool {
    matches!(text, "NaN" | "Infinity" | "-Infinity")
        || (text.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            && text.parse::<f64>().is_ok())
}

fn describe(numbers: &[Decimal]) -> Option<Numbers> {
    let scale = numbers.iter().map(|number| number.scale).max()?;
    let units = numbers.iter().map(|number| number.units_at(scale));
    let mut units = units.collect::<Option<Vec<_>>>()?;
    let (min, max) = (*units.iter().min()?, *units.iter().max()?);
    let count = units.len();
    let total = units
        .iter()
        .try_fold(0i128, |total, &n| total.checked_add(n));
    let average = total.and_then(|total| Decimal::divide(total, count as i128, scale));

    // Selecting the middle is linear, where sorting all of them is not.
    let (below, &mut middle, _) = units.select_nth_unstable(count / 2);
    let median = match below.iter().max() {
        Some(&other) if count % 2 == 0 => middle
            .checked_add(other)
            .and_then(|pair| Decimal::divide(pair, 2, scale)),
        _ => Some(Decimal {
            units: middle,
            scale,
        }),
    };

    let written = |units| Decimal { units, scale }.to_string();
    Some(Numbers {
        count: count as u64,
        min: written(min),
        max: written(max),
        average: average.map(|average| average.to_string()),
        median: median.map(|median| median.to_string()),
    })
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

    /// `units / 10^scale` over `by`, which is positive: with `scale` decimals, and up to
    /// four more when the quotient has them.
    fn divide(units: i128, by: i128, scale: u32) -> Option<Self> {
        let mut scale_of_quotient = scale + 4;
        let widened = units.checked_mul(10_000)?;
        let mut quotient = widened / by;
        if (widened % by).unsigned_abs() * 2 >= by.unsigned_abs() {
            quotient += widened.signum();
        }
        while scale_of_quotient > scale && quotient % 10 == 0 {
            quotient /= 10;
            scale_of_quotient -= 1;
        }
        Some(Self {
            units: quotient,
            scale: scale_of_quotient,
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
            let total = aggregate(cells.iter().copied());
            assert_eq!(
                (total.count, total.sum.as_deref()),
                (count, sum),
                "{cells:?}"
            );
        }
    }

    #[test]
    fn describes_the_cells_that_are_numbers() {
        let cases: &[(&[Option<&str>], [&str; 4])] = &[
            // Integers, an odd count and then an even one.
            (&[Some("9"), Some("1"), Some("2")], ["4", "1", "9", "2"]),
            (
                &[Some("10"), Some("1"), Some("2"), Some("4")],
                ["4.25", "1", "10", "3"],
            ),
            (&[Some("2"), Some("1")], ["1.5", "1", "2", "1.5"]),
            // Decimals keep their scale, and more only where the quotient has it.
            (
                &[Some("10.00"), Some("20.00")],
                ["15.00", "10.00", "20.00", "15.00"],
            ),
            (
                &[Some("0.1"), Some("0.2"), Some("0.2")],
                ["0.16667", "0.1", "0.2", "0.2"],
            ),
            (&[Some("-1"), Some("-2")], ["-1.5", "-2", "-1", "-1.5"]),
            (
                &[Some("-1"), Some("-1"), Some("0")],
                ["-0.6667", "-1", "0", "-1"],
            ),
            // NULLs, empty cells and text are left out.
            (
                &[None, Some("5"), Some(""), Some("paid"), Some("7")],
                ["6", "5", "7", "6"],
            ),
        ];
        for &(cells, [average, min, max, median]) in cases {
            let numbers = aggregate(cells.iter().copied()).numbers;
            let numbers = numbers.expect("there are numbers");
            let shown = [
                numbers.average.as_deref(),
                Some(numbers.min.as_str()),
                Some(numbers.max.as_str()),
                numbers.median.as_deref(),
            ];
            assert_eq!(shown, [average, min, max, median].map(Some), "{cells:?}");
        }
    }

    #[test]
    fn has_no_numbers_without_exact_ones() {
        let cases: &[&[Option<&str>]] = &[
            &[],
            &[None, Some(""), Some("ann")],
            &[Some("1"), Some("1e+20")],
            &[Some("1"), Some("NaN")],
            &[Some("-Infinity")],
        ];
        for &cells in cases {
            assert_eq!(aggregate(cells.iter().copied()).numbers, None, "{cells:?}");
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

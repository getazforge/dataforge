//! What the status bar says of the selected cells.

use gpui_kit::SharedString;

use crate::grid::SelectionSummary;

/// Characters the status bar has room for.
const LINE: usize = 90;
/// Of one value: a text's minimum may be a whole document.
const VALUE: usize = 40;

/// The line, and what did not fit in it, one value on each line.
pub(super) fn text(summary: SelectionSummary) -> (SharedString, Option<SharedString>) {
    let part = |label: &str, value: Option<String>| {
        value.map(|value| match value.char_indices().nth(VALUE) {
            Some((end, _)) => format!("{label} {}…", &value[..end]),
            None => format!("{label} {value}"),
        })
    };
    let mut line = vec![format!("Count {}", summary.count)];
    line.extend(part("Sum", summary.sum));
    let rest: Vec<_> = [
        part("Avg", summary.average),
        part("Min", summary.min),
        part("Max", summary.max),
        part("Median", summary.median),
    ]
    .into_iter()
    .flatten()
    .collect();
    let whole = [&line[..], &rest[..]].concat().join(" · ");
    if whole.chars().count() <= LINE {
        (whole.into(), None)
    } else {
        (line.join(" · ").into(), Some(rest.join("\n").into()))
    }
}

#[cfg(test)]
mod tests {
    use super::{SelectionSummary, text};

    #[test]
    fn what_does_not_fit_the_line_goes_to_the_tooltip() {
        let some = |value: &str| Some(value.to_owned());
        let summary = SelectionSummary {
            cells: 2,
            count: 2,
            min: some("ann"),
            max: some("bob"),
            ..SelectionSummary::default()
        };
        let (line, rest) = text(summary.clone());
        assert_eq!(line, "Count 2 · Min ann · Max bob");
        assert_eq!(rest, None);

        let long = "x".repeat(100);
        let (line, rest) = text(SelectionSummary {
            min: some(&long),
            max: some(&long),
            ..summary
        });
        assert_eq!(line, "Count 2");
        let cut = "x".repeat(40);
        assert_eq!(rest, Some(format!("Min {cut}…\nMax {cut}…").into()));
    }
}
